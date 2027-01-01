# A zenoh-pico config read from one file

Status: reference, 2026-12-13.

A pico C ABI program hands one file to its config and the sessions opened from it take their mode,
their endpoints, their scouting and the `zext` member (profile, policies, limits, key ids) from it.
This note states the API, the members read and the four rules.

## 1. API

```c
z_result_t zext_config_apply_file(z_loaned_config_t *config, const char *path);
```

The file is read whole and handed to the reader `zext_config_apply_document` uses: the file door is the
document door with a file in place of the text, so one document read through either door states the
same config. A loaned config, as `zext_config_apply_document` takes, not an owned one as zenoh-c's
`zc_config_from_file` makes: a pico program makes its config with `z_config_default` and amends it,
and the call order of rule 1 needs a config that already exists.

Built with the `config-document` capability, where the build has a host file layer (`os-host`, on
a POSIX host or Windows). A Zephyr image has no file door, as it reads no PEM
file. No new capability: the reader is one, and a build that reads a document's general members in
one door and not in the other would be two contracts for one document. The general members are read
by `zext_config_apply_document` too (a change of its contract: until now it read `zext` alone and stepped
over the rest).

The path is the C library's: a relative path is resolved against the process's current directory,
which for a program started by a host tool need not be the directory the file lies in, so
`zext/config.h` advises an absolute path. The file may start with one UTF-8 byte order mark, which Windows
editors write; the reader steps over one leading U+FEFF in either door, and a second is refused as
any other character outside JSON5 is. The file is read whole and at most
`ZEXT_CONFIG_FILE_MOST_BYTES` (1 MiB, 1,048,576 bytes): the read stops one byte past it and a larger file
is refused, so a wrong path naming a large file costs no more than that bound. zenoh's own reference
document is about 51 KB.

Codes: `ZEXT_ERR_NULL` for a null config or path; `Z_EINVAL` for a path that is not UTF-8 or whose
name does not end in `.json5` or `.json` (the names zenoh reads as JSON5, zenoh-config 1.10.2
`Config::_from_file`, which reads `.yaml` and `.yml` as YAML, a form this reader does not take);
`ZEXT_ERR_SYSTEM_GENERIC` for a file that cannot be opened or read to its end;
`ZEXT_ERR_CONFIG_INVALID_VALUE` for a file past `ZEXT_CONFIG_FILE_MOST_BYTES`, text that is not UTF-8 and
every document the reader refuses (an empty file among them); `ZEXT_ERR_CONFIG_FAILED_INSERT`
when the config's keys have no room for the values the document states.

## 2. The members read: one table

Each row is one document member and the pico key (`config.h.in`) that spells the same setting.
The reader walks the document once, keeps no tree, and holds the table as data: a member's path, its
key, the form of its value and how the value is written.

| document member | pico key | value read | value written |
|---|---|---|---|
| `mode` | `Z_CONFIG_MODE_KEY` 0x40 | `"client"` or `"peer"` | as read |
| `connect/endpoints` | `Z_CONFIG_CONNECT_KEY` 0x41 | array of locator strings (*) | each locator a value of the key, in place of those it held (**) |
| `listen/endpoints` | `Z_CONFIG_LISTEN_KEY` 0x42 | array of at most one locator string (*) | the locator |
| `connect/timeout_ms` | `Z_CONFIG_CONNECT_TIMEOUT_KEY` 0x57 | whole number an `int32_t` holds (*) | decimal |
| `connect/exit_on_failure` | `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY` 0x58 | boolean (*) | `true` / `false` |
| `listen/timeout_ms` | `Z_CONFIG_LISTEN_TIMEOUT_KEY` 0x59 | as `connect/timeout_ms` (*) | decimal |
| `listen/exit_on_failure` | `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY` 0x5A | boolean (*) | `true` / `false` |
| `scouting/timeout` | `Z_CONFIG_SCOUTING_TIMEOUT_KEY` 0x47 | whole number of milliseconds | decimal |
| `scouting/multicast/enabled` | `Z_CONFIG_MULTICAST_SCOUTING_KEY` 0x45 | boolean | `true` / `false` |
| `scouting/multicast/address` | `Z_CONFIG_MULTICAST_LOCATOR_KEY` 0x46 | `"<ip>:<port>"` | `udp/<ip>:<port>` |
| `timestamping/enabled` | `Z_CONFIG_ADD_TIMESTAMP_KEY` 0x4A | boolean (*) | `true` / `false` |
| `transport/link/tx/queue/congestion_control/drop/wait_before_drop` | none: the session's | whole number of microseconds, a negative one no end | how long a message that may be dropped waits, once over all of its links and groups; 0 waits for nothing, another thread's put that is writing among them (***); the session's limit `WAIT_BEFORE_DROP_US` where the document states none (its `zext/limits`, else its profile, else the build) |
| `transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments` | none: the session's | as `wait_before_drop` | how much longer the fragments of such a message may have it wait |
| `transport/link/tx/queue/congestion_control/block/wait_before_close` | none: the session's | as `wait_before_drop` | how long a peer may take nothing before a message that may not be dropped is given up on its link, but a reply made outside its query's callback, whose wait `zext/links.h` states; 0 gives it up at once where the link has no room; the session's limit `WAIT_BEFORE_CLOSE_US` where the document states none, as above |
| `zext` | none: the `zext` layer | as `zext_config_apply_document` reads it today | the layer |

(*) zenoh's mode-dependent form is read too: the value itself, or an object of `router`, `peer`
and `client`, of which the member of the session's mode is taken: the document's `mode`, else the
mode the config holds, else `client`, pico's default. A mode-dependent object with no member for
that mode states nothing.

(**) zenoh-pico's insert pushes this key, and its open dials every value it holds, the value pushed
last first. The document's locators are held so that the open reads them in the order the list
names them, the order zenoh dials a list in. The list is not copied while the document is read: the
reader keeps where it starts and reads it again when it writes the keys, so its length is bounded
by the config's rows (`CONFIG_ENTRIES`) and nothing else.

(***) A peer waited for in vain loses that message alone, counted in its link's
`messages_lost_this_life`; the messages after it are dropped there at once while the link has no
room, until the peer took one message more, and from then on one is waited for again: a peer slower
than its sender holds it for one wait at most for each message it takes. One wait in vain is that of
every such message until the peer takes more, so the first that is refused may come back with no wait:
the one before it waited the whole of it, found room at its end and answered as sent. A wait in vain
of a message that may not be dropped counts for them too: the first droppable one after it is dropped
there with no wait. The other way round it does not: one that may not be dropped waits its own whole
wait after such a drop. While another
thread's put waits for a peer's room, a droppable one may be dropped there at once, and is then counted, whatever
wait is stated: only a build with `tx-held-wait`, under that policy, has it wait out of its own
`wait_before_drop`. At a `wait_before_drop` of 0 a message may be dropped behind another thread's put
that is writing to the same peer though the peer has room, as zenoh-pico's is in a client and on a
group (`src/transport/common/tx.c`, its try of the transmit lock); a zenoh-pico peer's put takes the
lock of its peers first and waits there with no bound. A program that does not want the drop states a
short wait, as 10000.

Refused, not stepped over, because a session would open on something other than what the document
states: a value of a form zenoh's config does not take, `null` for an object member (`connect`,
`scouting`, ...) among them, which zenoh's JSON5 reader hands a struct as a unit and the struct
refuses; `mode: "router"` (pico has no router role); two or more endpoints in the `listen` list of
the session's mode (this config holds one listen endpoint); an `id` other than `null` (the zenoh id form
and the pico key's UUID form are not mapped yet); a `namespace` other than `null` (it would
prefix every key the session names); a `scouting/multicast/interface` other than `"auto"` (the scouting group's
locator takes no interface part here). An empty endpoint list states nothing.

Taken by the door and refused by the open, with `ZEXT_ERR_UNSUPPORTED` and the member's name in the log,
before anything is dialled or bound: a member that asks for a protection no session gives, because a
session opened over it would carry what its config says it must not. It is refused at the open and not
at the door so that a later document may take the ask back, and so that its code is not that of a
document that is wrong. What asks, and what states zenoh's own nothing and opens:

| member | asks | does not ask |
|---|---|---|
| `access_control` | `enabled: true` | `null`, no `enabled`, `enabled: false` |
| `low_pass_filter` | a list that holds a filter | `null`, `[]` |
| `transport/auth` | any value in it | `null` and objects of `null` |
| `transport/link/tls` | any value in it | `null`, `false`; `verify_name_on_connect`, `so_sndbuf` and `so_rcvbuf` whatever they state |
| `transport/link/protocols` | a list without the link of an endpoint the config names, so `[]` and a list of names no link has too | `null`, a list that has it |

The keys `Z_CONFIG_USER_KEY` and `Z_CONFIG_PASSWORD_KEY`, which no link of zenoh-pico's reads either, are
refused the same way unless their value is empty. No value of any of them is written in the log.

## 3. The four rules

**Rule 1, precedence: the call order decides the numbered keys.** The document writes each key it
states when the door is called, as `zp_config_insert` writes it, so the config holds the last value
written to a key by either door: an insert after the file replaces the file's value, and a file
after an insert replaces it for the keys the file states and no other. A second document writes the
keys it states; a key only the first stated keeps its value. The `zext` layer keeps its order-free
layering (`zext_config_set_policy` and `zext_config_set_profile` over the document, whatever the order; a
second document replaces the first's layer whole, whether or not it has a `zext` member). What a member beside
`zext` states that no key holds, the waits of `congestion_control`, the keys of `scouting/gossip` and the protections asked for, stands as
a key's value does, until a document states it again; the entries of `zext/listen-entries` go with the listen
list they name.
Reason: pico's config is one flat map of numbered keys whose values `zp_config_get` lends back,
with no record of which door wrote a value; a layer under the inserts would need the open and
`zp_config_get` to read two places. The order is zenoh-c's own: `zc_config_from_file` makes the
config and `zc_config_insert_json5` amends it afterwards. A program writes `z_config_default`,
`zext_config_apply_file`, then its overrides. The `zext` statements are layers resolved at the open
with a record of where each came from, which is why they stay order-free.

**Rule 2, unknown members: refused, as zenoh refuses them.** zenoh's `Config` is
`#[serde(deny_unknown_fields)]` (zenoh-config 1.10.2, `src/lib.rs`, the `validated_struct::validator!`
of `Config`), so `zc_config_from_file` answers an error for a member name zenoh does not have. The
reader refuses a name zenoh's config does not have at each level it walks: the top level, `connect`,
`listen`, `scouting`, `scouting/multicast`, `timestamping` and
`transport/link/tx/queue/congestion_control` with its `drop` and `block`; and every name it refuses today
inside `zext`, and the retired `wz`. A member zenoh has and no session of this ABI a use for (`routing`,
the rest of `transport`, `plugins`, `adminspace`, `connect/retry`, ...) is stepped over,
still checked as JSON5 and for depth, and named in the log as the session opens where it states
something other than `null`, `false` or empty: it tunes a zenoh runtime a pico session has no counterpart of,
and the file a zenoh-c program opens with must open here too. Below a stepped-over member the names
are not checked against zenoh's schema (this reader holds the names it walks, not zenoh's whole
schema). `scouting/gossip` is stepped over by this table and, in a build with the `gossip`
capability, read by the gossip reader from the same member (`crate::gossip`), each reader taking
its part of `scouting`.
Reason: a misspelt member silently stepped over is a session that opens on defaults the program did
not choose; zenoh-c refuses it, and so does this reader.

**Rule 3, the path on Windows is UTF-8, opened through the wide API.** The path is read as UTF-8,
turned into UTF-16 and opened with `CreateFileW`; on a POSIX host its bytes go to `open` as they
are. The certificate files of the TLS keys keep the narrow `CreateFileA` read, as zenoh-pico's Mbed
TLS opens them. Both are the platform's one file door (`wz_platform::file`), which the zenoh-c
ABI's `zc_config_from_file` reads through too.
Reason: zenoh-c takes the path as UTF-8 (`Z_EINVAL` otherwise) and opens it through Rust's
`std::fs`, which uses the wide API on Windows; a narrow open reads the bytes in the process's ANSI
code page, so a UTF-8 path with a non-ASCII character would name another file or none. There is no
zenoh-pico file door to follow here.

**Rule 4, all or nothing.** On every failure the config is left as it was: its numbered keys and its
`zext` layer. The door reads the whole document into rows first (no write), checks the `zext` layer
the way the open composes it (as `zext_config_apply_document` does now), checks that the config's keys
have room for every value the document states, and only then writes the keys and the layer. A key
whose value the config already holds is not written again, so handing one file twice takes no more
of the config's text than once, and a value `zp_config_get` lent stays where it was.
Reason: a half-applied file opens a session on a mixture of the old config and the new file, which
neither the program nor the file stated; zenoh-c's door makes a config or none.

## 4. Where the code is

Paths are of `crates/wz-capi-pico`.

- `src/config_policy.rs`: the walker reads the general members (the table above, in a module of its
  own, `src/config_members.rs`), and the document door applies keys and layer as rule 4 says.
- `src/config.rs`: methods only, no field: one on the config's key table that writes several values
  or none (the room check of rule 4 reads the table's private text) and its wrapper on the config.
  A field would meet the whole destructure of `ConfigState`'s copy, which other work extends.
- `src/os/windows.rs` and `src/os/unix.rs`: the read of a config file (rule 3).
- `zext/config.h`, two sample documents beside a C example (profile `standard` over the system's
  sockets, and `zext/transport: "application"` for a program that hands its config its own
  transport), and the codes the fuzz target `pico_config` holds the door to.

## 5. Left for later

`zext/drive`, the way a session is driven, once the door that states it on a config has landed: one
more member of the same reader, so the file states that too.
The `id` member in the pico key's UUID form; more than one listen endpoint; a scouting interface;
the names below a member that is stepped over.
