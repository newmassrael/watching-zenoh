# The fixed-keys profile

Status: design, 2026-12-01. Nothing here is built yet. It pays the store debt
`debt-pico-declarationless-profile-unnamed`: `deploy/wz-config.toml` declares one profile,
`standard`, and a program of the deployment class below has to state seven policies one by one.

## 1. The class and its name

A deployment of this class fixes its keys before any node runs: every node holds the same
dictionary of key ids (`zext/key-ids`, the `shared-key-ids` capability), names a key on the wire
by its id with no declaration first, and its other nodes send no declarations at all. Its nodes are
planned by address, and they are small: a handshake that echoes no cookie, ids compared byte by
byte as zenoh-pico compares them.

The profile is named `fixed-keys`, for the property every other value follows from. With the keys
fixed by the dictionary nothing has to be told at run time, so no peer answers an interest (the
write filter is off) and an id outside the dictionary never becomes resolvable (a query on it is
answered at once). Rejected names: `shared-key-ids` is the capability's, and the profile is more
than the dictionary; `declarationless` names an absence, and wz's own node still declares its
entities, by id; `static` says nothing of keys.

## 2. The values

The profile states every policy a document may state, as `standard` does, so a document that
names it opens the same session whatever defaults its build states (`WZ_POLICY_<NAME>`), and two
nodes of the deployment built apart still agree on what is visible on the wire. It is `standard`
except for the seven values below; a policy added later is stated in both profiles in its own
change (section 4).

| policy | `standard` | `fixed-keys` | why, for this class |
|---|---|---|---|
| `key-wire-form` | `declared` | `shared` | the other nodes read a key only against the dictionary and declare nothing a declared id could refer to |
| `handshake-cookie` | `stateless` | `fixed` | the other nodes' connectors echo no cookie, so under `stateless` their OpenSyn is refused and no link opens; the class is a closed set of planned nodes, so the flood resistance a sealed cookie buys is worth less than the link, and a held accept stays bounded by the bound on accepts in their handshake |
| `link-tie-order` | `zid-number` | `zid-bytes` | with `address-ports` the first wire bytes of a zid are the node's IPv4 address, so a byte order decides two crossing dials by address, a fact of the plan; `zid-number` would decide by the last wire byte, which is random. The other nodes compare byte by byte, and both ends must agree |
| `declaration-sync-pacing` | `off` | `on` | a reconnect replays wz's own declarations; small nodes are handed them in turns, not one burst, and the session is served between turns |
| `query-unanswerable-final` | `none` | `empty-final` | an id outside the dictionary is never declared later, so waiting gains nothing: the asker learns at once that no reply comes |
| `zid-derivation` | `random` | `address-ports` | a node's zid says where it is reachable, as the plan names it, and orders crossing dials by it (above) |
| `write-filter-scope` | `session` | `off` | the other nodes declare nothing, so a filter that waits for a declared match is never answered; `off` asks no interest and holds no write back |

What a profile cannot state, the document states beside it:

- the dictionary, `zext/key-ids`; a session opened under the profile with none is refused
  (`key-wire-form` `shared` with no dictionary);
- the node's own address, `zext/owned-address`, unless a listener binds one; a node that only
  dials and states none is refused at the open, never given a random zid;
- the pace, `zext/limits` `DECLARATION_SYNC_BURST_MESSAGES` (8) and
  `DECLARATION_SYNC_INTERVAL_MS` (10), which keep their defaults otherwise;
- an endpoint toward a stock node (a router), whose key wire is `declared` by
  `zext/key-ids/links` (`zext_config_key_wire_form_for`); a router role refuses any form but
  `declared`, so the profile is for clients and peers.

## 3. How a program names it

The profile is one row of `[[profile]]` in `deploy/wz-config.toml`, generated into `PROFILES`
(`crates/wz-session-core/src/policy_generated.rs`) and into the enum of `zext/profile` in
`deploy/wz-config.schema.json`. Every reader looks a profile up in `PROFILES`, so no reader
changes:

- pico C ABI: `zext_config_set_profile(config, "fixed-keys")` (`config-policy`), or a document whose
  `zext` member names it, handed as text to `zext_config_apply_document` (`config-document`):
  `{ zext: { profile: "fixed-keys", "owned-address": "192.0.2.7", "key-ids": ... } }`;
- the same document as a file, `zext_config_from_file` (branch `cfg-file-1201`,
  `docs/design/pico-config-file.md` there): the file door hands its `zext` member to the same
  reader, `read_profile` of `crates/wz-capi-pico/src/config_policy.rs`;
- zenoh-c ABI and the Rust API: the document's `zext/profile`, read by
  `wz_session_core::policy_document`.

`zext/policies` overrides any value of the profile, as over `standard`. A build needs
`shared-key-ids` (without it a session whose key wire is not `declared` is refused at the
open) and a door that names a profile. A host build with a door allows every value; an
image whose domains keep only its defaults refuses the profile where they differ, as it refuses
`standard`.

Base: the change needs none of the file reader's code, so it is based on `origin/main`. The one
test of the file door naming the profile, and a sample file beside `config_file.json5`, go in
after both have landed.

## 4. How each value is verified

Declaration (`scripts/lib/wz_config.py --check`, run by the main session): each value is one of
its policy's, and every profile states every policy a document may state (the rule `standard`
alone had before), so a new policy cannot reach this one through a build's default.

A session that derives its zid from the node's address and is given none (it only dials, states
no zid and no `zext/owned-address`) is refused by the pico ABI's `z_open` before any engine is
asked, with `ZEXT_ERR_NO_OWNED_ADDRESS` (-22) and a log line that name the missing address; the
cooperative engine answers the same code when a listener names no address of the node. Every
sample of the profile states `owned-address`.

Unit tests, each red when the value or the refusal it holds changes:

- `wz-session-core`: `fixed-keys` equals `standard` but for the seven rows of section 2, each
  at its value; a document naming it resolves each of the seven with `Origin::Profile`, and
  `zext/policies` overrides one of them.
- `wz-capi-pico`: `zext_config_set_profile` resolves every value from the profile, and with a
  listener and no key ids the open refuses the `shared` key wire (`Z_EINVAL`; a build
  without `shared-key-ids` answers `ZEXT_ERR_UNSUPPORTED`); a document with the key ids and the
  own address opens a dialling session; the refusal above, for the profile and for the policy
  alone, and a listener, an own address and a random zid each passing it.
- `wz-capi-coop`, on the simulated world: two nodes under the profile, the dialler with no zid,
  open on the zid its own address heads, replay paced, and a put named by the dictionary's id
  reaches the listener; a query on an id outside the listener's dictionary ends at once, where the
  same listener under `query-unanswerable-final = none` sends nothing back (the CONTROL).
- The cookie and the tie order are the session core's rules, which the cooperative engine runs
  as they are: `session_actions/bundle_tests.rs` (an OpenSyn with the configured cookie under
  `fixed`) and `link_admission.rs` (`zid-bytes` keeps the dial of the lower id from the first
  byte).
- Write filter: the cooperative engine reads `write-filter-scope` only once branch `wfscope`
  (`debt-write-filter-per-link-scope`) lands. Its test of `off` under the profile goes in
  after it.

Against such a deployment: the `scripts/app-plane-oracle.sh` lane, with the counterpart's
party built not to echo the cookie, key wire `shared` and the dictionary. The lane file states
`session.profile`, which wz's party writes as `zext/profile` into the document it hands for
`owned_address`, and the lane's key-wire binding reads the profile's form. The `standard`
control runs first and must fail:

| order | lane file | expected |
|---|---|---|
| 1 | `session.profile` `standard`, `key_ids.forms` `shared` on both sides, `owned_address`, dictionary | FAIL in the runs where wz listens: the counterpart's OpenSyn with no cookie is refused |
| 2 | `session.profile` `fixed-keys`, `owned_address`, dictionary, no `WZ_POLICY_*` | PASS, every aspect of the three checks |
| 3 | the same as 2 without `owned_address` | FAIL: wz's party that only dials is refused at the open with `ZEXT_ERR_NO_OWNED_ADDRESS` (-22) |

The lane does not show crossing dials, the replay's pace or an empty final on the wire; those
three are held by the tests above against each policy's contract.
