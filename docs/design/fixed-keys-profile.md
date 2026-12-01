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

- pico C ABI: `zext_config_profile(config, "fixed-keys")` (`config-policy`), or a document whose
  `zext` member names it, handed as text to `zext_config_document` (`config-document`):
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
its policy's; the completeness rule `standard` has today is held for every profile, so a new
policy cannot reach this one through a build's default.

Unit tests, each red when the value in the declaration changes:

- `wz-session-core`: `fixed-keys` equals `standard` but for the seven rows of section 2, each
  at its value; a document naming it resolves each of the seven with `Origin::Profile`, and
  `zext/policies` overrides one of them.
- `wz-capi-pico`: `zext_config_profile` and the document door take the name; the refused cases
  at the open: no dictionary, no own address and no listener address, and a build without
  `shared-key-ids`.
- `wz-capi-coop`, one test per value on a session opened under the profile:
  - key ids: a put names its key by the dictionary id, no key declaration sent;
  - cookie: a connector that echoes an empty cookie opens;
  - tie order: two crossing dials keep the link of the lower address;
  - pacing: a replay leaves in turns;
  - empty final: a query on an id outside the dictionary gets a final at once;
  - zid: the zid starts with `zext/owned-address`.
  - Write filter: the cooperative engine reads `write-filter-scope` only once branch `wfscope`
    (`debt-write-filter-per-link-scope`) lands. Its test of `off` under the profile goes in
    after it.

Against such a deployment: the `scripts/app-plane-oracle.sh` lane, with the counterpart's
party built not to echo the cookie, key wire `shared` and the dictionary. Its lane file today
states the policies one by one in `wz.build_env`; it learns `session.profile`, which wz's
party writes as `zext/profile` into the document it already hands for `owned_address`, and the
lane's key-wire binding reads the profile's form. Expected:

| lane file | expected |
|---|---|
| `session.profile` `fixed-keys`, `owned_address`, dictionary, no `WZ_POLICY_*` | PASS, every aspect of the three checks |
| the same with `standard` and `key_ids.forms` `shared` on both sides | FAIL in the runs where wz listens: the counterpart's OpenSyn with no cookie is refused |
| the same as the first without `owned_address` | FAIL: wz's party that only dials is refused at the open |

The lane does not show crossing dials, the replay's pace or an empty final on the wire; those
three are held by the `wz-capi-coop` tests above against each policy's contract.
