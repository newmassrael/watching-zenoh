# What a full listener tells the peer it refuses

Status: reference, 2026-12-09.

A session that listens takes each connection as a face of its own until it holds as many as
`max_faces` admits, or has no place or memory left for another. The session policy `link-refusal`
decides what the peer of a connection past that bound reads before the connection ends.

## 1. What upstream does

- **zenoh** refuses a link past the count it holds with a Close that carries the reason
  `MAX_LINKS` (`io/zenoh-transport/src/unicast/universal/transport.rs` @
  `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`). The Close is written on the link
  before it is closed (`io/zenoh-transport/src/unicast/manager.rs` @
  `let _ = link.close(Some(reason)).await;`), and a peer's open reads it in place of the answer to
  its handshake (`io/zenoh-transport/src/unicast/establishment/open.rs` @
  `"Received a close message (reason {}) in response to an InitSyn on: {}",`).
- **zenoh-pico** closes a connection past its count of peers before it reads anything
  (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
  `_Z_INFO("Refusing connection as max connections currently reached");`): the peer reads the
  stream's end alone.

A connection past the handshakes under way (`accept_pending`) is another refusal, before anything
is read, and keeps its own policy (`accept-pending-close`), as zenoh closes it with nothing said
(`io/zenoh-transport/src/unicast/manager.rs` @
`tracing::trace!("Closing link for preventing potential DoS: {}", link);`).

## 2. The feature

| | Meaning | wz mechanism | A caller's part | How a gain is measured |
|---|---|---|---|---|
| link-refusal | A peer that a full node turns away learns that the node is full, rather than reading a broken link, so it neither retries at once as on a fault nor reports an error that is not one. | `link-refusal` = `close-with-reason` (upstream, the default) or `fin` (zenoh-pico's own value, the default of the zenoh-pico preset). Decided at the one place a link taken off a port is given no face (`Session::accept_links`, on `Untaken::Full` from `AddedFaces::take_face`). | A program states `fin` for the reference's behaviour. | Not a gain claim: the two values are the two presets' behaviours. What a refused peer reads is pinned byte for byte by the test. |

## 3. The refusal

Under `close-with-reason` the session, holding no row for the link and so no session on it:

1. reads away what the peer sent first (a few reads at most), so that closing the socket ends the
   stream in order and does not answer with a reset that can take the Close with it;
2. writes a Close of the link (the session flag clear, as upstream's link close builds it) with
   the reason `MAX_LINKS`, as the link's last write, ahead of anything else;
3. has the link written as far as its wire takes it, then lets the link go.

Under `fin` the link is let go of unread, and its end is what the peer reads.

A link of datagrams (`udp/`, `dtls/`, `quic/` with `rel=0`, a serial line) has no end to read. A
peer refused with nothing written on one waits for the answer until its own handshake's time is
spent, though the refusal was made at once, so the Close is written under `fin` too, and the link
let go of behind it: `fin` states what a peer reads, the end of its link, and there the Close is
that end. Which links these are is the link's to say (`LinkKind::brings_each_once`). Upstream
writes the Close on a link of any kind (`io/zenoh-transport/src/unicast/link.rs` @
`pub(crate) async fn close(&self, reason: Option<u8>) -> ZResult<()>`), and zenoh-pico listens on no
`udp/` endpoint (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
`static z_result_t _z_udp_posix_listen(`), so its silence is a stream's alone.

The link admission refuses the second link to a node the session holds the same way, at the
OpenSyn. A node that died with no word and opens again is refused until the lease of its old link
ends it, and the Close is what lets it dial again at its own pace in the meantime.

The log of a build that has one says both ends of it. The listener tells a link it has no face for
by its peer's locator and by `max_faces`, at the first and at each doubling
(`link from tcp/10.0.0.4:40001: the session does not take it: none of its max_faces 10 is free; 1 so
far`), and the node that dialled tells each of its tries (`dial 0: handshake_closed_by_peer`, or
`handshake_link_lost` where the link's end is all it reads).

## 4. Costs

Four bytes on the stack at the refusal; no table, row or allocation. A build whose log is told
keeps one count for the session.

## 5. Tests

- `wz-capi-coop` `listen`: `a_full_listener_tells_a_refused_connection_why_where_the_policy_says`
  (the bytes a refused peer reads under each value), `a_connection_past_max_faces_is_closed_unread`
  (`fin`, with its control), `a_link_to_a_node_the_session_holds_is_refused_as_the_link_refusal_policy_says`
  (the admission's refusal of a stream), `a_link_refused_over_datagrams_reads_why_under_either_link_refusal`
  (both refusals of a link of datagrams), `a_node_refused_beside_its_old_link_dials_again_and_waits_out_no_handshake`
  (what the refused node does with it, as a client and as a peer).
- `wz-capi-coop` `link_unplaced`: what the log says of a refused link at the listener and at the
  node that dialled.
