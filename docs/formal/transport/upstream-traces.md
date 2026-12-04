# Upstream zenohd runs as traces of the transport chart

This page is the recording half of one verification step: runs of the pinned upstream router
(zenohd 1.10.2, the version `scripts/build-zenohd.sh` builds) judged as behaviours of the proposed
transport chart (`sources/session/proposed/transport.scxml`, its seams beside it, and the model of
[README.md](README.md)). The judge and its trace schema are being written in SCE as an ADR for
observed-only traces; until that ADR lands nothing here is judged against the model, and the port
from a capture to a trace is not written. What is here: the catalogue of behaviours, the lane that
records them, the mapping from the wire to the chart, and the steps the wire cannot show.

## Method

Trace validation under partial observation (Cirstea, Kuppe and Merz, 2018). An implementation run
yields a sequence of observed events; the run is accepted when some behaviour of the specification,
projected onto the observable events, equals that sequence, with the unobserved steps of the
specification interleaved wherever the specification allows them. A sequence that no behaviour
explains is a divergence, and the judge names the first observed event it could not place.

Here the specification is the chart's model, one row per link end, and the implementation is
zenohd. Each run gives two kinds of observation:

- the transport messages on the wire, read from a pcap by wz's own dissector (`wz-analyze`), each
  with the pcap's per-packet timestamp, its direction and its order in its stream;
- the stimuli the lane applied (a process started, a process stopped with SIGSTOP or resumed with
  SIGCONT, the capture started and stopped), each with the wall-clock instant the lane took it, on
  the same clock as the pcap's timestamps.

One capture holds both ends of a link, so one message is two observations: a send on the sender's
row (a `transport_seam` operation) and an input on the receiver's row (an event the host hands the
chart). The steps no capture holds are listed under "Hidden steps"; the judge interleaves them, and
the timestamps bound the timers among them (a `lease.check` that expires a row cannot come before
`lease_ms` of silence from the peer).

## The lane

`scripts/formal/upstream_traces.py`, declared to bx as the command `upstream-traces`:

    bx --command upstream-traces

It builds `wz-analyze`, provisions zenohd at the pin (`scripts/build-zenohd.sh` copies it from the
machine's oracle store, or builds it there), checks that the binary answers with the pinned version,
and plays each scenario inside the user and network namespace of `scripts/lib/netns-sandbox.sh`.
Inside, the play itself writes a pcap of the namespace's loopback while the scenario runs, from a
packet socket bound to `lo` in a thread of its own; each packet carries the kernel's receive
timestamp in nanoseconds, and of the two copies `lo` hands a packet socket (as sent and as
received) only the received one is kept, with TCP and UDP the only traffic recorded. Afterwards each
capture is read with `wz-analyze <capture> --messages --fields --health --json`, and each catalogue row is
checked against what was read. `--only <scenario>[,...]` plays a subset; `--check <dir>` judges
captures already written without playing; `--selftest` drives the reader and every judgement over
synthetic documents and runs in Layer C0.

Why a pcap in a namespace and not a recording proxy: the namespace sandbox is what Layers Z, M and
C1bs already run in on build machines without sudo, and bx places it by its `userns-netns`
capability. A proxy would be a party of its own in every run: it would accept the dialer's
connection itself, so a refused dial, its reset, the dialer's retry spacing and a stopped peer's
silence would be the proxy's behaviour and not zenohd's, and it could not carry the multicast group
at all. On a loopback that only the scenario's processes use, the pcap is the whole wire.

What the host must give: the `userns-netns` capability (bwrap able to make a user and network
namespace and hold CAP_NET_ADMIN, CAP_NET_RAW and CAP_SYS_ADMIN in it), `bwrap`, `ip`
and `cargo` on PATH, and the zenohd oracle at the pin (in the machine's oracle store, or the pinned
toolchain and network for `scripts/build-zenohd.sh` to build it, with its core examples, of which
the lane uses `zenoh_z_get`). `WZ_ZENOHD_BIN` names another zenohd at the pin, as for Layer Z.
The lane does not use tcpdump: a host confines its tcpdump (AppArmor on Ubuntu), the confinement
follows it into the sandbox, and there it refused tcpdump the capture path and the lane the signal
that stops it. A packet socket needs only the CAP_NET_RAW the sandbox already holds. A capture the
kernel dropped packets of fails its scenario rather than being judged.

Everything is written under the artifact root, never into the checkout, at
`$WZ_ARTIFACTS/target/upstream-traces/`: per scenario a directory with `capture.pcap`,
`stimuli.json` (each stimulus with `at_ns` on the pcap's clock and `mono_ns`), `scenario.json`
(the scenario, its catalogue rows with their chart paths, the lease, keep-alive and retry settings,
the capture's packet and drop counts, and whether it played), each process's configuration
(`<name>.json5`) and log (`<name>.log`, at
`RUST_LOG` debug for zenoh-transport and the runtime, a host witness for hidden steps the wire does
not carry) and `dissect.json`; and `verdict.json` beside them, one entry per row.

A row fails when its wire half is not in its capture. It never passes empty: a scenario that did not
play, a capture with no transport message, and a capture the dissector did not read whole (a reason
in its verdict, a declined message, a listing cut short) fail every row of that scenario. The log
carries, per scenario, a READ line with what the capture held and what the dissector said of it
(its `complete` and `reasons`, and every nonzero counter of its capture and health groups), then
each row's PASS or FAIL with its evidence: the captures stay on the host that ran the lane.

One reason is answered by the capture and not taken as a hole. On `lo` no TCP or UDP checksum is
ever finished: the stack leaves the field holding the pseudo-header sum for a device to complete,
and loopback has none. wz-analyze counts such a segment partial, not verified and not failed
(`crates/wz-capture/src/link.rs`, `TransportChecksum`), and with not one verified it names
`checksums_uncorroborated`: nothing corroborates the payloads, which is true of every loopback
capture. The kernel states the same per frame (`TP_STATUS_CSUMNOTREADY` in the packet socket's
auxiliary data), which classic pcap has nowhere to carry and the capture counts into
`scenario.json`. When that is the only reason, no checksum failed, and the segments the reader
left partial are no more than the frames the kernel marked, the reading is taken as whole; any
other reason, a failed checksum or a count the kernel does not cover fails the scenario. The one
loopback segment that does verify is a reset the kernel sends for a refused dial, whose checksum it
computes itself, which is why a capture holding one reads complete.

Settings common to every scenario: endpoints on 127.0.0.1, lease 2000 ms with `keep_alive` 4 (a
keep-alive every 500 ms), the dialer's retry from 500 ms doubling to 2000 ms, multicast scouting and
gossip off; routers unless a row says otherwise.

## The catalogue

| Row | Scenario: processes and what makes it happen | Chart run (inputs in brackets are hidden) | Checked on the wire | Upstream |
|---|---|---|---|---|
| open-initiator | `open`: router A listens on :7501, router B dials it; both idle 5 s | B: Idle -[link.open]-> Dialing -[dial.made]-> Opening.SentInitSyn (`send_init_syn`) -init_ack.received-> Opening.GotInitAck (`send_open_syn`) -open_ack.received-> Established | B sends InitSyn then OpenSyn; A answers InitAck then OpenAck | `io/zenoh-transport/src/unicast/establishment/open.rs` @ `async fn send_init_syn`; `io/zenoh-transport/src/unicast/establishment/open.rs` @ `async fn recv_open_ack` |
| accept-responder | `open` | A: Idle -[link.taken]-> Accepting.AwaitingInitSyn -init_syn.received-> Accepting.SentInitAck (`send_init_ack_with_cookie`) -open_syn.received-> Established (`send_open_ack`) | the same flow, read from A's side | `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `async fn recv_init_syn`; `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `async fn send_open_ack` |
| keepalive | `open` | both: Established -[keepalive.tick]-> Established (`send_keep_alive`), repeated; -[lease.check]-> Established while the peer is heard | at least 3 KeepAlive each way after the handshake, no Close | `io/zenoh-transport/src/unicast/universal/link.rs` @ `let message: TransportMessage = KeepAlive.into();` |
| lease-expiry | `lease`: router B listens on :7511, router A dials it; after 2.5 s B gets SIGSTOP, then 6 s pass | A: Established -[lease.check]-> Closing (close_reason 5, `send_close_frame_with_reason`) -[closing.timeout or link.lost]-> Released -[dial.next]-> Dialing -[dial.made]-> Opening.SentInitSyn (`send_init_syn`) | on the admitted flow A sends at least 2 KeepAlive more than B and nobody sends Close; a later flow carries A's InitSyn and nothing from B | `io/zenoh-transport/src/unicast/universal/link.rs` @ `bail!("{link}: expired after`; `zenoh/src/net/runtime/orchestrator.rs` @ `let _ = runtime.peer_connector_retry(endpoint).await;` |
| close-generic-sender | `close-generic`: router A listens on :7521; `zenoh_z_get -m client` opens to it, queries for 1 s and exits, dropping its session | client: Established -[session.close]-> Closing (close_reason 0, `send_close_frame_with_reason`) -[link.lost]-> Released -[dial.ended]-> Closed | the client's last message is Close(0) with S clear | `zenoh/src/api/session.rs` @ `impl Drop for Session`; `io/zenoh-transport/src/unicast/manager.rs` @ `let _ = tu.close(close::reason::GENERIC).await;`; `io/zenoh-transport/src/unicast/universal/transport.rs` @ `p.push_transport_message(msg, Priority::Background);` |
| close-generic-receiver | `close-generic` | A: Established -peer.close-> Released -[link.gone]-> Closed | the same flow; A sends no Close | `io/zenoh-transport/src/unicast/universal/rx.rs` @ `TransportBody::Close(Close { reason, session })` |
| auth-refused-responder | `auth`: router A listens on :7531 with a user-password dictionary; router B dials with the right user and a wrong password; 4 s | A: Accepting.SentInitAck -[establishment.ext_rejected]-> Closing (close_reason 0, `send_close_frame_with_reason`) -[link.lost]-> Released | A answers OpenSyn with Close(0), S clear, and sends no OpenAck | `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `.recv_open_syn((&mut state.link.ext_auth, open_syn.ext_auth))`; `io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `Invalid password.`; `io/zenoh-transport/src/unicast/establishment/accept.rs` @ `let _ = link_unicast.close(reason).await;` |
| auth-refused-initiator | `auth` | B: Opening.GotInitAck -peer.close-> Released -[dial.exhausted]-> Backoff -[backoff.over]-> Dialing -[dial.made]-> Opening.SentInitSyn | at least 2 flows refused the same way: B dials again after each refusal | `io/zenoh-transport/src/unicast/establishment/open.rs` @ `Received a close message (reason {}) in response to an OpenSyn on` |
| close-self | `self`: router A listens on :7541 and dials it; 4 s | A's accepting row: Accepting.SentInitAck, then a Close the chart has no input for (no transition writes reason 7); A's dialing row: Opening.GotInitAck -peer.close-> Released | A answers its own OpenSyn with Close(7), never OpenAck | `io/zenoh-transport/src/unicast/manager.rs` @ `Attempt to establish transport to itself`; `io/zenoh-transport/src/unicast/manager.rs` @ `let _ = link.close(Some(reason)).await;` |
| close-max-sessions | `max-sessions`: router A listens on :7551 with `transport/unicast/max_sessions` 1; router B dials it, 2 s later router C does; 4 s | A, C's link: Accepting.SentInitAck, then a Close the chart has no admission input for; C: Opening.GotInitAck -peer.close-> Released | B's OpenSyn gets OpenAck; C's gets Close(2), S clear | `io/zenoh-transport/src/unicast/manager.rs` @ `Max transports reached` |
| close-max-links | `max-links`: router A listens on :7561 and :7562; router B dials both; 5 s | A, the second link: Accepting.SentInitAck, then a Close the chart has no admission input for; B, that link: Opening.GotInitAck -peer.close-> Released | one link gets OpenAck; the other's OpenSyn gets Close(4), S clear | `io/zenoh-transport/src/unicast/universal/transport.rs` @ `return Err((e.into(), l, asl, close::reason::MAX_LINKS));` |
| dial-backoff | `dial-backoff`: router A dials :7571 where nobody listens; after 4 s router B listens there; 3 s | A: Idle -[link.open]-> Dialing (`dial_endpoint`) -[dial.exhausted]-> Backoff -[backoff.over]-> Dialing, repeated, then -[dial.made]-> Opening.SentInitSyn ... Established | at least 3 connection attempts to :7571 that carry no message, then an admitted flow | `zenoh/src/net/runtime/orchestrator.rs` @ `let wait_time = period.next_duration();` |
| group-join | `multicast`: peers A and B listen on `udp/224.0.0.225:7581#iface=lo`, `transport/multicast/join_interval` 500 ms; 3 s, then B gets SIGSTOP, 5 s, SIGCONT, 3 s | each: Idle -[group.create]-> GroupOpening (`open_multicast_link`) -[link.ready]-> GroupRunning (`enter_running`, `send_join`) -[join.tick]-> GroupRunning (`send_join`), repeated | Joins to the group from 2 sources, at least 3 each | `io/zenoh-transport/src/multicast/manager.rs` @ `self.open_transport_multicast(endpoint).await?;`; `io/zenoh-transport/src/multicast/link.rs` @ `let message: TransportMessage = Join {` |
| member-discovered | `multicast` | each member's row of the other: Idle -[member.discovered]-> MemberActive (`init_rx_seq`) | each member's Joins reach the group the other listens on | `io/zenoh-transport/src/multicast/rx.rs` @ `pub(super) fn handle_join_from_unknown(` |
| member-lost | `multicast` | A's row of B: MemberActive -[lease.check]-> MemberExpired (`emit_peer_lost`) -[member.recycle]-> Idle -[member.discovered]-> MemberActive | in packet order, a run of at least 6 of A's Joins between two of B's (B silent for more than its lease), and B's Joins again after it | `io/zenoh-transport/src/multicast/transport.rs` @ `let _ = c_self.del_peer(&c_locator, close::reason::EXPIRED);` |

Close reasons upstream defines and which of them reach the wire
(`commons/zenoh-protocol/src/transport/close.rs` @ `pub const GENERIC: u8 = 0x00;` and the constants after it):

- 0, generic: a session closed by its owner (close-generic) and an extension refused in the
  handshake (auth-refused-responder).
- 2, invalid: a session past `max_sessions` (close-max-sessions), and a bad cookie or a malformed
  handshake message (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `Unknown cookie.`).
- 4, max links: close-max-links.
- 7, connection to self: close-self (`io/zenoh-transport/src/unicast/manager.rs` @ `close::reason::CONNECTION_TO_SELF,`).
- 5, expired: never on the wire. Unicast lease expiry closes the link without a Close
  (lease-expiry), and a multicast member's expiry is local (member-lost).
- 1 (unsupported), 3 (max sessions, `commons/zenoh-protocol/src/transport/close.rs` @ `pub const MAX_SESSIONS: u8 = 0x03;`)
  and 6 (unresponsive): defined, and sent by no site of the pinned release; a session past
  `max_sessions` is refused with 2.

Not covered: a bad cookie and an unknown mandatory extension. Upstream programs only send cookies
they were given and extensions they know, and this lane runs upstream programs only; both need a
crafted peer, which is wz's half and a later item.

zenohd itself never sends Close(0) when it is stopped: it parks its main thread and installs no
signal handler (`zenohd/src/main.rs` @ `std::thread::park();`), so SIGTERM ends it with the
links reset. That is why close-generic uses a client program, whose dropped session closes.

## From the wire to the chart

| On the wire (as `wz-analyze` names it) | Sender's row: `transport_seam` operation | Receiver's row: chart input |
|---|---|---|
| Init, A clear (InitSyn) | `send_init_syn`, on entering Opening.SentInitSyn | `init_syn.received` in Accepting.AwaitingInitSyn |
| Init, A set (InitAck) | `send_init_ack_with_cookie`, on entering Accepting.SentInitAck | `init_ack.received` in Opening.SentInitSyn |
| Open, A clear (OpenSyn) | `send_open_syn`, on entering Opening.GotInitAck | `open_syn.received` in Accepting.SentInitAck, or the host's refusal of it: `establishment.ext_rejected` or `framing.error` (the Close that follows shows which reason) |
| Open, A set (OpenAck) | `send_open_ack`, on `open_syn.received` | `open_ack.received` in Opening.GotInitAck |
| KeepAlive | `send_keep_alive`, on `keepalive.tick` in Established | none of its own: it moves `heard_ms`, which the next `lease.check` reads |
| Close(r), S clear | `send_close_frame_with_reason` with `close_reason` r, on entering Closing; the seam's `encode_close` states the bit as clear | `peer.close` in Opening.GotInitAck, Accepting.SentInitAck or Established |
| Join | `send_join`, on entering GroupRunning and on each `join.tick` | `member.discovered` in a member row's Idle for a source not yet a member; otherwise it moves that row's `heard_ms` |
| Frame, Fragment, other messages | not chart inputs | they move `heard_ms` (received) and `sent_ms` (sent) |
| TCP SYN (in the pcap, below the dissector's messages) | `dial_endpoint`, on entering Dialing | `link.taken` on the listener once accepted |
| TCP connect completed / refused | `dial.made` / `dial.next` or `dial.exhausted` on the dialer, the host's reading of the socket | |
| TCP FIN or RST on an open link | `release_link`, `lose_link` or `let_go` on the side that ends it | `link.lost` on the other side |

The session seam's operations (`enable_rx_tx_regions`, `record_established_at`, `bring_up`,
`leave_established`, `free_pool_slots`, `enter_running`, `init_rx_seq`, `emit_peer_lost`) have no
wire image. They follow the state the chart enters, and zenohd's debug log is their only witness.

## Hidden steps

- **The chart's timers**, its delayed sends: `dial`, `open_bound`, `step` (the handshake's per-step
  bounds), `accept_bound`, `lease`, `keepalive`, `closing`, `backoff` and `beacon` (`join.tick`).
  Each fires inside the process; only its effect can reach the wire (a KeepAlive, a Join, a re-dial
  after a backoff). The judge places them; the timestamps bound where.
- **The host's classifications**: `link.open`, `link.taken`, `dial.made`, `dial.next`,
  `dial.exhausted`, `dial.ended`, `dial.gone`, `link.gone`, `link.lost`, `link.close`,
  `session.close`, `establishment.ext_rejected`, `framing.error`, `handshake.held`,
  `tx.congestion.exhaust`, `departure.told`, `group.create`, `link.ready`, `multicast.stop` and the
  member row's `member.discovered`, `member.rejoined`, `member.lost` and `member.recycle`. Each is a
  decision the host takes from something it saw (a socket's state, a decoded message, its owner's
  call); the wire shows at most the cause, never the decision.
- **The host's own events**: the stimuli are observed (the lane records them), but what a stopped
  process would have done is not; a SIGSTOP removes a row's steps, it adds none.

## What the captures will show against the chart

Read from the pinned source; each is the judge's to confirm on a capture:

1. Unicast lease expiry sends no frame upstream (lease-expiry): the chart's Closing on
   `lease.check` sends Close(5) before the link goes. Either the chart lets that Closing send
   nothing, or wz differs from the preset on purpose and the judge must be told so.
2. Admission refusals (close-self, close-max-sessions, close-max-links) are answered upstream with
   Close(7), Close(2) and Close(4) in place of OpenAck. The chart's Accepting.SentInitAck has no
   input that writes 7 or 4 and writes 2 only on `framing.error`: admission is not modelled.
3. A refused dialer does not answer a Close in the handshake
   (`io/zenoh-transport/src/unicast/establishment/open.rs` @ `Received a close message (reason {}) in response to an OpenSyn on`, which returns no reason to send back), which is the chart's
   `peer.close` in Opening.GotInitAck.
4. Multicast member loss is silent on the wire: the only observation is the gap in Joins.

## The judge

Waits on SCE's ADR for observed-only traces: its trace schema decides what a capture is turned into
(which observations, which clock), and its judge runs the chart's model against it. Neither is
written here, nor is the port from a capture to that schema. This lane stays the recorder; its
`scenario.json` already names, per row, the chart run a trace of that capture must be a behaviour
of.
