# Choosing policies and limits at run time

One library serves every profile: the policies and limits of a session are chosen when it opens,
by a configuration document handed to its config before `z_open`.

## An example

```c
z_owned_session_t session;
z_owned_config_t config;
z_config_default(&config);
zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447");
z_result_t rc = zext_config_apply_document(z_config_loan_mut(&config),
    "{ zext: { profile: \"standard\", policies: { \"entity-timestamp-opt-in\": \"on\" } } }");
if (rc != Z_OK) { /* refused: the config is as it was */ }
z_open(&session, z_config_move(&config), NULL);
```

## A document as text or as a file

The document is the zenoh JSON5 document a zenoh-c program opens with, so one file configures
both. A program hands its text to `zext_config_apply_document`, or the file itself to
`zext_config_apply_file`:

```c
z_config_default(&config);
z_result_t rc = zext_config_apply_file(z_config_loan_mut(&config), "C:\\deploy\\node.json5");
```

The path is UTF-8 (opened through Windows' wide API, so a name outside ASCII opens the file it
names) and a relative one is resolved against the process's current directory, which a program
started by another tool may not share with the file: pass an absolute path. The file's name ends
in `.json5` or `.json`, the names zenoh reads as JSON5 (a YAML file zenoh would read is refused
here), it may start with one byte order mark, and it holds at
most `ZEXT_CONFIG_FILE_MOST_BYTES` (1 MiB). A path that is not UTF-8 or names no such file answers
`Z_EINVAL`, a file that cannot be read `ZEXT_ERR_SYSTEM_GENERIC`, a larger one
`ZEXT_ERR_CONFIG_INVALID_VALUE`; otherwise the file door answers what the text door answers for its
text.

## zenoh's members

zenoh's members of the document are written to zenoh-pico's keys when the door is called, as
`zp_config_insert` writes them, so a key holds the last value either door wrote: insert after the
document what the program overrides.

| Document member | Key |
|---|---|
| `mode` (`client` or `peer`) | `Z_CONFIG_MODE_KEY` |
| `connect/endpoints`, each locator in place of those the key held, dialled in the order named | `Z_CONFIG_CONNECT_KEY` |
| `listen/endpoints` (at most one) | `Z_CONFIG_LISTEN_KEY` |
| `connect/timeout_ms`, `connect/exit_on_failure` | `Z_CONFIG_CONNECT_TIMEOUT_KEY`, `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY` |
| `listen/timeout_ms`, `listen/exit_on_failure` | `Z_CONFIG_LISTEN_TIMEOUT_KEY`, `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY` |
| `scouting/timeout` | `Z_CONFIG_SCOUTING_TIMEOUT_KEY` |
| `scouting/multicast/enabled`, `scouting/multicast/address` | `Z_CONFIG_MULTICAST_SCOUTING_KEY`, `Z_CONFIG_MULTICAST_LOCATOR_KEY` (`udp/<address>`) |
| `timestamping/enabled` | `Z_CONFIG_ADD_TIMESTAMP_KEY` |

A value zenoh lets differ by mode (`{ router: ..., peer: ..., client: ... }`) is read for the
session's mode: the document's, else the config's, else `client`. A member zenoh has that a
pico session has no counterpart of (`routing`, `transport`, `plugins`, ...) is stepped over.
`examples\config_file.json5` and `examples\config_file_application.json5` (a session over the
program's transport) are two such files.

## The zext member

A second document replaces what the first's `zext` member stated. The members of `zext`, whose
every name and value `config\config.schema.json` lists:

- `profile`: a named set of policy values the session starts from. `standard` states every
  policy at upstream's behaviour, whatever this build's defaults are. `fixed-keys` is
  `standard` but for a deployment whose nodes share one dictionary of key ids and send no
  declarations: keys go by id, a peer that echoes no handshake cookie opens, the zid starts
  with the node's own address, the write filter asks nothing, a query on an id outside the
  dictionary is answered at once and a reconnect replays declarations in turns. A document that
  names it states the key ids and `owned-address` beside it (example below).
- `owned-address`: the node's own IPv4 address, which heads a zid derived from the address
  (`zid-derivation` `address-ports`); a session that only dials, states no zid and no
  `owned-address` under that policy is refused by `z_open` with `ZEXT_ERR_NO_OWNED_ADDRESS`.
- `policies`: a policy's id mapped to one of its values' ids, over the profile.
- `limits`: a session limit's id mapped to a whole number or `"unbounded"`, over the build's.
- `key-ids`: the key ids every node of the deployment shares (the shared-key-ids capability).
- `version`: the version of the document's format, `1`; a document that states another is
  refused.
- `transport`: what the links of the session open on, `"system"` (the system's sockets, as when
  nothing is stated) or `"application"`, the transport the program hands the config
  (`zext_config_set_transport`); `z_open` refuses a config whose document states `"application"` and
  that was handed none, and a library without that door refuses the document.

### A fixed-keys node

A dialling node of a fixed-keys deployment, in a library with the shared-key-ids and
config-document capabilities (the address and the keys are made up):

```c
zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447");
z_result_t rc = zext_config_apply_document(z_config_loan_mut(&config),
    "{ zext: { profile: \"fixed-keys\", \"owned-address\": \"192.0.2.7\","
    "  \"key-ids\": { dictionary: [ { id: 7, key: \"lab/rig/speed\" } ] } } }");
```

## How the policies compose

A session's policies are composed lowest first: this build's defaults, the profile
(`zext_config_set_profile`'s, else the document's), the document's `policies`, then each
`zext_config_set_policy` statement. A config handed no document opens under this build's defaults.

## What the door refuses

The door checks the document when it is handed, as the open will compose it, and answers
`ZEXT_ERR_CONFIG_INVALID_VALUE` (-89), leaving the config with what it held before, for: text
that is no JSON5 object; a `zext` member that is not an object, that names a member other than
the ones above, or that names one twice; a profile, a policy, a value or a limit this build does
not have; a value of a policy that this build's domain leaves out; a policy or a limit only the
build decides; a limit of a runtime rather than of a session; a limit's value that is neither a
whole number nor `"unbounded"`; a refused part of `key-ids`; a name zenoh's configuration does
not have, or a member stated twice; `mode` `router`; more than one locator for the session's
mode; an `id` or a `namespace` other than `null`; a scouting interface other than `auto`. Values
the config's keys have no room for answer `ZEXT_ERR_CONFIG_FAILED_INSERT` (-95), the config again as
it was. A NULL config or text answers `ZEXT_ERR_NULL`. The code is the whole answer: the door names no reason. `examples\profiles.c`
hands it four refused documents and checks that each leaves the config as it was.
