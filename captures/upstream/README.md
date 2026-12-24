# Captures of upstream software

Real captures of upstream zenoh, each taken to hold one behaviour of this
workspace's reader to the bytes upstream writes, and read by the test each
section below names.

They are real captures, as the files of `../corpus/` are, and are anonymised
the same way (`scripts/lib/capture_anonymise.py`, scope `own`: the capturer
started every container on a network of its own), with `corpus.json5` here
saying what each one is. They are NOT in the calibration corpus, and that is
the reason this directory exists: every zenoh file of `../corpus/` feeds the
counts model 2 of the zenoh verdict is computed from
(`crates/wz-capture/src/zenoh_corpus_tests.rs`,
`the_corpus_measures_the_counts_model_two_is_computed_from`), so a capture added
there to hold a behaviour would move the verdict's weights as a side effect.
A file here can join the corpus when the verdict's owner decides to measure
it.

`.githooks/pre-push` holds every file here to being a fixed point of the
anonymiser (`capture_anonymise.py --verify-corpus captures/upstream`), as it
does the corpus.

## `zenoh-1-10-0-udp-multicast.pcap`

Read by `crates/wz-capture/src/upstream_capture_tests.rs`.

Two stock `eclipse/zenoh:1.10.0` peers on one UDP multicast group, and 30 PUTs.

| | |
|---|---|
| link type | 1 (`LINKTYPE_ETHERNET`), the bridge of a docker network of its own |
| packets | 42: each peer's JOIN every 2.5 s (6 each), and the 30 PUTs, one FRAME a datagram |
| flows | 2, one per peer's sending socket, toward `224.0.0.224:7447` |
| JOINs | header `0xa7` (Z and T set, S clear), version 9: the default ring, stated |
| taken | 2026-11-02 |

Both peers ran `mode: "peer"`, listened on `udp/224.0.0.224:7447`, and had
multicast scouting and gossip off. One ran the REST plugin on port 8000 and was
sent `PUT /demo/sample` 30 times, 100 ms apart, with the bodies `value 1` to
`value 30`; the other ran the storage manager with a memory storage on
`demo/**` and timestamping on, which the storage manager requires. `tcpdump -i
<bridge> 'udp port 7447'` ran from before either peer started, so each flow's
first message is its sender's first JOIN.

### What it holds

A sender's FRAME SNs on a multicast group are judged on the ring its JOIN
states and from the `next_sn` it states. As captured, every one of the 30 frames
after the JOINs is judged and none is missing; with one frame taken out, one SN
is missing, whichever frame it is, except the last, which no later frame
reveals. The JOINs state the default ring because stock zenohd writes no other
(`io/zenoh-transport/src/multicast/link.rs` @ `resolution: Resolution::default(),`),
whatever `transport.link.tx.sequence_number_resolution` says; a JOIN that states
another ring is held in `wz-session-core` (`passive::join_ring_tests`).

### Taking it again

Run two such peers on a docker bridge network, capture the bridge, PUT through
the REST peer, then:

```sh
python3 scripts/lib/capture_anonymise.py --in raw.pcap \
    --out captures/upstream/zenoh-1-10-0-udp-multicast.pcap --scope own
```

The SNs start at a random value and the zids are new on every run, so a new
capture is a new file: the tests read the counts above, not its bytes.

## `zenoh-1-10-2-chain-abandoned.pcap` and `zenoh-1-10-2-chain-waited-out.pcap`

Read by `crates/wz-integration-tests/tests/it/files/recorded_stalled_chains.rs`.

One stock zenohd 1.10.2 sending a 56 KiB Put as a fragment chain to a subscriber
whose link stopped reading inside the chain, twice: for 400 ms, longer than the
50 ms the router gives a droppable chain (`max_wait_before_drop_fragments`), and
for 5 ms.

| | |
|---|---|
| link type | 1 (`LINKTYPE_ETHERNET`); the segments are what the relay between the two read, each in a TCP packet of its own from `127.0.0.1:40000` (the subscriber) or `:7447` (the router), 1 us apart, so the times say the order and nothing else |
| abandoned | 23 packets: the handshake and the subscription, 15 fragments, one empty batch, the first fragment of the next chain, where the capture ends |
| waited out | 35 packets: the handshake and the subscription, and the 29 fragments of one chain, whose last ends the capture |
| taken | 2026-12-25 |

The router keeps its default budget; its transmit queue is one batch deep and its
send buffer small, so it runs out of room inside the first chain. The publisher is
upstream's `z_pub` with congestion control `drop`, and the subscriber is a wz
client that offers a batch of 2048 bytes.

### What they hold

The router that gives a chain up means to end it with a `0x3 Drop` fragment and
writes an empty batch instead. The census reads that wire as one chain superseded
by the next, and no chain dropped by its sender or out of order; the other wire
as one chain completed.

### Taking them again

```sh
cargo run -p wz-integration-tests --example record_stalled_chains
```

on a host with the pinned zenohd and its `z_pub` example (`scripts/build-zenohd.sh`),
and when the pin moves: the test says what the recorded release does, so a later
release that writes the marker is only seen by a new recording. The recorder
writes a capture only if the wire is the one its name says, and writes it as the
anonymiser leaves a file. How many fragments leave before the hold is taken
varies, so the counts of the test and of the table above are the new file's.

## `zenoh-1-10-2-session-publishing.pcap`, `-subscribing.pcap` and `-routed.pcap`

Read by `crates/wz-integration-tests/tests/it/files/recorded_zenohd_sessions.rs`.

Three whole sessions between a wz client, which dials, and one stock zenohd 1.10.2.

| | |
|---|---|
| link type | 1 (`LINKTYPE_ETHERNET`); the segments are what the relay between the two read, each in a TCP packet of its own from `127.0.0.1:40000` (wz) or `:7447` (the router), 1 us apart, so the times say the order and nothing else |
| publishing | 7 packets: the handshake, three Puts to `demo/tapped`, which nobody subscribed to, in two Frames, and the router's first KeepAlive |
| subscribing | 7 packets: the handshake, the prefix `demo` and the subscriber `demo/**` in a Declare each, and the router's first KeepAlive |
| routed | 10 packets: as subscribing, then the three Puts a second wz client made to `demo/routed`, which the router forwards in two Frames, and a KeepAlive of each side |
| taken | 2026-12-25 |

The router writes a KeepAlive once it said nothing for a whole keep-alive interval,
so a capture that ends at its first one holds all it had to say, however fast the
host was.

### What they hold

A router with nothing to route says no more than its handshake, a subscription is
the one interest of its session, and what the router routed reads as it was
published. Between them the three hold every message name a TCP session of these
kinds carries; the test gives the reason for each name they do not.

### Taking them again

```sh
cargo run -p wz-integration-tests --example record_zenohd_sessions
```

on a host with the pinned zenohd (`scripts/build-zenohd.sh`), and when the pin
moves. The recorder writes a capture only if the wire is the one its name says, and
writes it as the anonymiser leaves a file. How the Puts are batched into Frames
varies, so the sequences of the test and of the table above are the new file's.
