# wz-fuzz

Coverage-guided fuzz targets, built with libFuzzer and AddressSanitizer by the
nightly `rust-toolchain.toml` here pins. `scripts/fuzz.sh` builds, seeds,
replays and runs them; Layer Fz of `scripts/run-ci.sh` replays every seed and
committed reproducer through each target on every push, and
`.github/workflows/fuzz.yml` fuzzes each target every night.

## What is fuzzed

Two surfaces take bytes wz did not make.

**The C ABI doors a consumer hands outside bytes to** (package `wz-fuzz`):

| target | what it drives |
|--------|----------------|
| `pcap` | the capture doors of `wz-capi-dissect` |
| `live` | the live-dissection doors, fed a capture packet by packet |
| `transport` | the doors that read one transport message |
| `text` | the filter, keyexpr and declaration-text doors |
| `proto` | the schema doors |
| `e2e` | the end-to-end protection profile doors |
| `selector_term` | the field document's sentences, held to the soundness oracle |
| `replay` | the mutation and plan doors of `wz-capi-replay` |
| `config` | the config verdict of `wz-capi-c` |
| `sender` | the end-to-end sender of `wz-capi-c` |

**The pico C ABI's own doors** (`zext_*`, package `wz-fuzz-pico-ext`), in the
build the package makes of the library:

| target | what it drives |
|--------|----------------|
| `pico_transport` | a session dialled over a transport the program supplies, fed through `zext_transport_received` as a stream or as datagrams, after a far end the harness plays answered its handshake |
| `pico_config` | the doors that state a config's policies, profile, zenoh document, key ids and key-wire forms, the runtime's limits document, and what an open would ask of the system |
| `pico_e2e` | the end-to-end sender and the receiving judge, every frame the sender builds judged again by a receiver of the same profile |
| `pico_instance_key` | the instance keyer over a schema and a description, its last values held to what was recorded or set |
| `pico_catalog` | the message catalog reader, every entry read back and found again, and the sender, receiver and supervision rows it makes |
| `pico_payload` | the payload schema reader and a catalog message's payload: bytes decoded, values set and read at paths, and what it encodes decoded into the same bytes |
| `pico_stream_supervisor` | the reception supervisor of periodic streams, stepped on a model clock: streams added, received, their senders absent and present, polls, and the losses it tells |
| `pico_node` | the node's own instruments: the clocks a program registers, the event ring written and read, and the checkpoint supervisor whose hook calls back into its doors |
| `pico_statements` | what a program states before a session reads it: a segment sender's splits, the object pools, a session's region, a link's settings, an encoding's parts, a closed key set and the TLS library's memory |
| `pico_session` | a session opened with its declarations over a transport the program supplies, driven and timed by the program, fed what its one peer sends, and asked to redeclare, its token's state, its links and memory, what its peers declare, its writes with their statements, its publisher's settings, its resource snapshot and its tasks |
| `pico_replies` | the replies a session's one peer sends: gets told how they ended, a get addressed to one node, and a replay subscriber's rounds, replies and live samples |
| `pico_tls` | the records a peer sends over a `tls/` link: a client of a listening session, and the server a session dials, at the far end of a loopback socket |
| `pico_links` | entities, keys, puts and gets limited to a set of a session's links and their sets read back, writes retried, a config's table of links, a link that fails for a cause told to a link events listener, channels and history caches in the program's own memory, the history clock and the share of rows kept for caches |
| `pico_transfer` | the transfer receiver over storage the target lends and the transfer sender of the same profiles: frames the fuzzer writes, payloads a sender of the same protection protects and messages the transfer sender cuts, joined, polled and reset, every receipt's message held to the storage, every count to its last and every frame cut to the sender's largest |

**The package library itself** (`pico-dll/`): the DLL of a host profile as
the package build links it, built on Windows under AddressSanitizer with libFuzzer's
coverage, and a C program compiled with MSVC's `/fsanitize=address /fsanitize=fuzzer`
that drives it (`scripts/lib/pico_windows_fuzz.py`, the `fuzz-windows` job of
`.github/workflows/fuzz.yml`). No cargo package builds it, so `scripts/fuzz.sh`
does not list it:

| target | what it drives |
|--------|----------------|
| `pico-dll/pico_transport.c` | the input of `pico_transport`, read the same way by the package DLL: a session dialled over the program's transport, the handshake answered, the fuzzer's bytes handed in through `zext_transport_received` |

**The network ingress, the bytes a peer sends into a session.** Each target
reads its input as the units of a link, each behind its two-byte
little-endian length, as a stream link frames them:

| target | package | what it drives |
|--------|---------|----------------|
| `ingress_frames` | `wz-fuzz` | `wz-session-core` with no session: each unit walked message by message (`parse_inbound_consuming`, its observer form and its form over a unit that can be shared), each Frame's records walked strict, best-effort, as a rejoined chain and as a lowlatency unit, and read again with each network message's lent codec, and each Fragment handed to a reassembly Router, lending or borrowing its completed chains |
| `codec_roundtrip` | `wz-fuzz` | the generated codecs of the network messages (Push, Request, Response, ResponseFinal, Declare, Interest, Oam), each value read from a peer's bytes held to its round trip |
| `session_unicast` | `wz-fuzz-session-heap` | a unicast session of the heap profile, driven by the cooperative runtime's pump through the copying receive and the reassembly, into an application layer with a subscriber and a queryable on every key |
| `slot_session` | `wz-fuzz-session-slot` | a session of the per-session slot profile (the MCU client node's), read in place, with the session shell's slot application layer on its events |
| `coop_read` | `wz-fuzz-coop-engine` | the cooperative engine behind the C ABI (`wz-capi-coop`), read as a C program reads it, with a subscriber and a queryable on every key |

The three session targets open their session to a far end the harness plays:
it answers the session's dial with the hand-written InitAck and OpenAck of
`wz-session-wire-fixtures`, and every unit of the input reaches the session
after that, as a datagram from that peer. No socket is opened: the link is the
harness's. A target fails on every input when that handshake does not open the
session, so a harness that no longer opens one is seen at once and not as a
night of fuzzing that reached nothing.

What each target holds beside not crashing, reading out of bounds or leaking
is stated in its header comment. In short: the reads of one message agree
across their forms and account for every byte; the owned and lent walks of a
Frame read each record at the same bytes; a codec's value survives its round
trip; the Router delivers a chain exactly when it says it completed one; every
outcome a session reports renders; a heap session's live heap grows by less
than `GROWTH_LIMIT` (`wz_host_test_support::fed_input`) on any input; a slot
session allocates nothing from its handshake to its last datagram and gives its
slot and its pump cell back.

## Why several packages

Cargo unifies the features of the packages one invocation builds. The session
targets build the session shell on three profiles (the heap profile, the
per-session slot profile, the C ABI's engine), which must meet neither each
other nor the dissector's selection, so each is a package of its own and
`fuzz.sh build` builds each package in an invocation of its own
(`scripts/lib/fuzz_seeds.py --packages` names the package of each target).

`pico-ext` writes no feature list: its doors are fuzzed in the build of the
package, so `fuzz.sh build` resolves `configs/profiles/host-peer-ext-admin.conf`
(`fuzz_seeds.py --features-of`, through the resolver the verification lanes
use, after provisioning the pinned Kconfig interpreter) and names the result on
cargo's command line. Each name is a feature of the package that forwards to the
library's feature of that name; a capability the profile comes to name that no
row forwards is refused by name. A person running `cargo fuzz` inside
`crates/wz-fuzz` passes the same `--features` for these targets.
`fuzz.sh lint` compiles every package the same way, with all its targets and
on the main workspace's toolchain, through clippy with warnings denied; it is Layer
Fzl, which a landing that moves the profile, the library or a target runs, so
such a refusal or a door moved out from under a target is red there.
What the ingress targets share is two test crates of the product workspace,
`wz-host-test-support` (`fed_input`) and `wz-session-wire-fixtures`
(`opening`), which depend on no crate of the session shell for the same reason.
The dependency goes this way alone: `layer_direction_gate` refuses a manifest
of the product that names a path of this workspace, so a body a product test
runs too (`coop_read`) lies in the product's crate, and the target reads it
there.

## Seeds

`scripts/lib/fuzz_seeds.py` writes each target's seeds from the files this
tree holds. An ingress target's seeds are the UDP and TCP payloads of the
captures under `captures/`, as the units of one stream per capture, and a
few units written there (an empty Frame each way, a KeepAlive) for a tree that
holds no capture of a session.

## Running one

```
bash scripts/fuzz.sh lint                        # every package through clippy
bash scripts/fuzz.sh regress ingress_frames      # every seed and reproducer once
bash scripts/fuzz.sh run slot_session 600 2      # fuzz for ten minutes, two workers
```

A crash is written to `target/fuzz/artifacts/<target>/`; the commit
that fixes it copies the input to `regressions/<target>/` (`regressions/README.md`).
