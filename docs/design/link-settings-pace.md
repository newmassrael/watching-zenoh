# One link's batch, lease and pace, and one group's

Status: in progress, 2026-12-17.

`zext_config_set_link_settings` states, for one endpoint the configuration dials, listens on or
joins, what that link is opened with apart from the session's (`docs/design/zext-link-settings.md`):
today its sequence-number width, its first sequence number and its carrier. This note extends the
same statement to the link's batch, lease and keep-alive, and to a group's beacon interval and
member capacity, and fixes the order of the remaining per-link facts (the crossing of two dials
and a read of a link's own) before the code.

## 1. What upstream does

- **Batch, lease and keep-alive are one value per node.** `transport/link/tx` holds them
  (`commons/zenoh-config/src/defaults.rs` @ `lease: 10_000,`, with `keep_alive: 4` and
  `batch_size: BatchSize::MAX` beside it), and every link of the node offers them in its InitSyn and
  OpenSyn; the batch a link uses is the smaller of the two offers.
- **A socket's buffers are one value per link.** An endpoint carries them in its config
  (`commons/zenoh-protocol/src/core/endpoint.rs` @ `pub fn config(&self) -> Config<'_>`),
  which the TCP link reads (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @
  `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`), and the node's own
  `transport/link/tcp/so_rcvbuf` is rendered into each endpoint's config where the endpoint
  states none (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = c.so_rcvbuf() {`,
  and `so_sndbuf` beside it).
- **A group's beacon interval and member capacity are one value per node**
  (`commons/zenoh-config/src/defaults.rs` @ `join_interval: Some(2500),`, with
  `max_sessions: Some(1000)` beside it).
- **zenoh-pico** builds all of them in, one value per node.

## 2. The rule of three layers

A value a link or a group is opened with is read from three layers, the narrowest that states it:

    build      the bound the build was made with (its limits, its capabilities)
    session    the configuration's value, inside the build's bound
    link       the endpoint's statement, inside the session's

For a value that sizes memory or the wire (the batch, a group's member capacity) the inner layer
may only lower the outer: a link's batch is at most the session's, which the session's buffers
are sized to, so a statement never asks for memory the open did not size. For a value of time
(the lease, the keep-alive count, the beacon interval) the inner layer states its own value inside
the bound the session's own value is judged by: a slow carrier needs a longer lease than the
session's, and nothing is sized by it. A statement past its bound is refused at `z_open`, before
anything is bound or dialled, as a stated origin past its ring is today.

## 3. The features

| | Meaning | wz mechanism | A caller's part | How a gain is measured |
|---|---|---|---|---|
| link batch | A link over a carrier that carries small frames sends batches it carries, while the node's other links keep large ones. | `LinkSettings::batch_size`, at most the session's batch; the link offers it in its handshake, and the batch both ends use is the smaller offer, as upstream negotiates. | A program states a listener's or a dialled link's batch through the statement of its endpoint. | Frames and bytes on a narrow link and on a wide one of the same node, against the node-wide batch upstream has: counted on the wire of one run. |
| link lease and keep-alive | A link is judged lost on its own carrier's clock: a short lease on a link that must fail fast, a long one on a slow carrier, in one node. | `LinkSettings::lease_ms` and `keep_alive`, offered in that link's handshake and run by that link's session. | A program states them per listener or dialled link. | Time from a link's silence to its loss, on two links of one node with two leases, against upstream's one lease. |
| link batch on the endpoint | A link's batch is written where the link is: the endpoint the program dials or listens on, as the comparison targets write theirs. | The endpoint's `#batch_size=` (`BATCH_SIZE_KEY`, `link-settings`), read by the link with the rest of its statement and judged where the open writes the endpoint's row, for every ABI; section 4.1. | A program writes the key into the endpoint. | The link batch's. |
| link socket buffers | A link's kernel buffers fit its carrier. | Already there: the endpoint's `#so_rcvbuf=` and `#so_sndbuf=` (`stream-socket-buffers`), upstream's own surface; the pico ABI keeps them on a `tcp/`, a `tls/` and a `udp/` endpoint under `link-settings`, so a listener and a link each state their own. | A program writes them into the endpoint. | `udp/` alone: upstream reads neither key of a datagram link. A group's locator takes them too: a receive size under 400,000 bytes is refused, the unstated default is the larger of 1,310,720 and four of the longest message, and a Linux host needs `net.core.rmem_max` raised to hold it (`zext/links.h`, `zext_config_group`). |
| group beacon and capacity | One node beacons a busy group less often than a quiet one, and holds a member count per group. | `LinkSettings::join_interval_ms` and `max_members` on the group's endpoint, into the group's profile (`GroupProfile`), which already holds them per group; the capacity at most the session's. | A program states them per group it joins. | Beacons per second on each of two groups of one node. |
| crossing dials | When two nodes dial each other at once, both keep the same link. | Later step: today `link-admission` keeps the link the node with the lower zid dialled, one rule per session; a per-link rule is a member of the same statement. | A program states the rule its peers use. | The links kept after N crossing dials, both ends read. |
| a read of its own | A link or a group is read by a task of its own, so a slow link does not delay the others. | Later step: today one read task reads every face, or the program arms the session's task (`zext_session_task_arm`); the face's read slot is already per face. | A program runs the task. | Delay of one link's samples while another link floods, one task against one per link. |

No gain is claimed until it is counted.

## 4. The statement

`LinkSettings` (`crates/wz-session-core/src/link_settings.rs`) gains five members, each `None` for
the session's value: `batch_size`, `lease_ms`, `keep_alive`, `join_interval_ms`, `max_members`.
A member of a group's kind stated for an endpoint that is not a group, or of a link's kind stated
for a group, is refused at the open with the endpoint named, as a statement that reaches no link is.
The times of a link's tries, of its handshake's exchanges, of a send's wait and of the open's wait
for its first link, and a group's count of keep-alives, are members of the same statement; their
table is `docs/design/link-paths.md`, section 3.
The judgement of each member against the session's layer is `LinkSettings::admit_under`, which
the open already calls for the origin.

The C door's struct gains the same members at its end, zero for the session's, under the sized
rule: a program built against the earlier header reads them as zero.

### 4.1 The batch on the endpoint

An endpoint states its links' batch in its config part, beside the keys of its link:
`tcp/192.0.2.7:7447#batch_size=2048`. The key is wz's own; no link of either preset reads it.

| | |
|---|---|
| key | `batch_size` (`wz_session_core::locator_grammar::BATCH_SIZE_KEY`), with `link-settings` |
| schemes | every IP link: `tcp/`, `udp/`, `tls/`, `ws/`, `quic/` and `quic-datagram/`, on an endpoint to dial and one to listen on alike; a `quic/` link's reader takes these keys of its config part and no other, its TLS material reaching the dial apart from the text |
| value | a decimal number from 1 to the session's batch (`transport/link/tx/batch_size`), which sizes every link's buffers; the first value where the key is written twice, as the socket buffers are read |
| default | the key absent: the session's batch |
| refused | 0, a value that is no `u16`, and one past the session's batch: the open refuses the endpoint by its row, as it refuses any value of an endpoint its reader refuses, before anything is bound or dialled, and never cuts the value to the bound |
| beside the door | a statement made through `zext_config_set_link_settings` for the same endpoint that states a batch keeps its own |
| on the wire | a dialled link offers it in its InitSyn, a link taken on the endpoint's listener in its InitAck; the batch both ends use is the smaller of the two offers, as upstream negotiates |
| without `link-settings` | the key is one no link of the build reads: the pico ABI refuses a sealed endpoint for it and passes over it, told, on any other, and the zenoh-c ABI and the Rust API refuse the endpoint by the key's name |
| the tokio engine | reads it on no link and refuses the endpoint by the key's name where it reads an endpoint to dial or listen on (`LocatorParseError::KeyNotRead`), never passing it over as an unknown key |

The link reads the key with the rest of its statement (`LinkSettings::read_endpoint_config`), and
the open judges it where it writes the endpoint's text into its row
(`LinkSettings::admit_endpoint_config`), the one body of every ABI.

A link whose MTU is smaller than the session's batch is stated with this key at the MTU: its frames
are cut to it and a longer message is fragmented, as a link of upstream's caps the batch it offers
at its MTU. No key of its own states an MTU.

### 4.2 A link that does not batch

Each key of the endpoint's config is a row of one table (`wz_session_core::locator_grammar`): a
number is a `NumberKey`, a word is a `WordKey`, each read by the one reader of its kind.

| | |
|---|---|
| key | `batching` (`wz_session_core::locator_grammar::BATCHING_KEY`), with `link-settings` |
| schemes | as the batch's |
| value | `off`: the link writes each message as a frame of its own, at once; no window opens on it, neither the program's (`zp_batch_start`), the one the session's senders pace, the hold of a query's replies nor a burst's |
| default | the key absent: the link batches as the session does |
| refused | any other word, and the key with an empty value: the open refuses the endpoint by its row, as for the batch |
| statement | `LinkSettings::unbatched`, a link's member alone: a group and a statement made for a node refuse it |
| without `link-settings` | as the batch: the pico ABI refuses a sealed endpoint for it and passes over it, told, on any other, the zenoh-c ABI and the Rust API refuse the endpoint by the key's name |
| the tokio engine | refuses it by the key's name, as the batch |

## 5. Order

1. The statement and its judgement in the session core, with its tests.
2. The cooperative engine: a link's handshake parameters from its statement (`place_wire`), a
   group's profile from its endpoint's (`Session::join_group`), with a test of each that reads
   what the peer is offered.
3. The C door's members, the header and the ABI's pending record.
4. Crossing dials, then a read of a link's own, each with a note of its own first.
