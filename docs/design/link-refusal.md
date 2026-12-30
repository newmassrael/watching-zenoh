# What a full listener tells the peer it refuses

Status: reference, 2026-12-30.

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
| link-refusal | A peer that a full node turns away learns that the node is full, rather than reading a broken link, so it neither retries at once as on a fault nor reports an error that is not one. | `link-refusal` = `close-with-reason` (upstream) or `fin` (zenoh-pico's own value, the default). Decided at the one place a link taken off a port is given no face (`Session::accept_links`, on `Untaken::Full` from `AddedFaces::take_face`). | A program whose peers are to read why states `close-with-reason`, unless clients of zenoh-pico are among them (§3.2). | Not a gain claim: the two values are the two presets' behaviours. What a refused peer reads is pinned byte for byte by the test. |

## 3. The refusal

Under `close-with-reason` the session, holding no row for the link and so no session on it:

1. reads what the peer sent first (a few reads at most), which answers the opening of a framing that
   has one;
2. writes a Close of the link (the session flag clear, as upstream's link close builds it) with
   the reason `MAX_LINKS`, as the link's last write, ahead of anything else, as far as its wire
   takes it;
3. ends the sending half of the stream, reads once what came meanwhile, since a socket let go of
   over unread bytes answers with a reset that can take the Close with it, and lets the link go.

None of it waits for the peer, neither for room nor for its end: the refusal is made on the thread
that reads the session's other links. A message that reaches the listener's host only after the link
went is answered with a reset by that host all the same. A peer whose stack keeps what it received
before a reset (Linux) reads the Close then; one whose stack throws it away (Windows) may read the
reset alone.

Under `fin` the link is let go of unread, and its end is what the peer reads.

The link admission refuses a link past the count its listening address states (`max_links`) the same
way, at the InitSyn: the peer reads the Close in place of the InitAck, or the end alone under `fin`.
It is the InitSyn that names the node, so a link past the count to a node the session holds is told
there from one to another node (`LinkAdmission::arrives`). Only a link whose handshake was under way
when another took the last place is refused for the count at its OpenSyn, behind its InitAck, and
reads the same there. A second link to a node the session holds is refused at the OpenSyn. The
listener ends such a link in the turn that refuses it, under either value, and its place is free for the next connection whether or
not the peer keeps its own end open. A node that died with no word and opens again is refused until
the lease of its old link ends it, and dials again at its own pace in the meantime. A client of
zenoh-pico told why has no pace of its own there (§3.2).

### 3.1 A link of datagrams

A `udp/` link has no end to read, and nor has a serial line. What `fin` leaves its peer to read is
decided by what the link was refused for:

| refused for | `fin` | `close-with-reason` |
|---|---|---|
| the faces the session holds (`max_faces`), at the InitSyn | nothing | Close, `MAX_LINKS` |
| the links its address states (`max_links`), at the InitSyn, or at the OpenSyn where the last place went meanwhile | nothing | Close, `MAX_LINKS` |
| a node the session holds by another link, at the OpenSyn | Close, `MAX_LINKS` | Close, `MAX_LINKS` |

Past a count nothing is said because a Close is the last word to a client of zenoh-pico (§3.2). Told
nothing, that client gives up its dial after 10 s (`vendor/zenoh-pico/cmake/feature_config.cmake` @
`set(Z_TRANSPORT_CONNECT_TIMEOUT 10000 CACHE STRING`), dials again a second later, and is taken once there is
room. A node of this library gives a dial over datagrams a turn of its handshake's time, dials again
as the turn ends, and once the whole time is spent tells `ZEXT_LINK_CAUSE_TIMEOUT`, where a Close
is `ZEXT_LINK_CAUSE_PEER_FULL` at once: over `udp/` a full listener of `fin` is told from no
listener by nothing.

A second link to a node held is told, under `fin` too: it is the node itself, started again before
its old link's lease ended, and with nothing said it would be back only at the end of a turn that
began before that. Where one address is past its count and holds the node as well, the node is the
reason. Which of the two refused is the admission's to say (`LinkAdmission::port_refused`).

zenoh-pico listens on no `udp/` endpoint (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
`static z_result_t _z_udp_posix_listen(`), so it has no such refusal of its own to follow, and zenoh
writes the Close on a link of any kind (`io/zenoh-transport/src/unicast/link.rs` @
`pub(crate) async fn close(&self, reason: Option<u8>) -> ZResult<()>`).

The refused link's place on the port is free in the same turn, and the port keeps nothing of its
peer: a datagram that comes again is judged as the first was. An InitSyn opens a link, which is
refused as that one; an OpenSyn finds none and is dropped.

A `dtls/` listener cannot be silent. It knows its peer's first message only once the secure channel
stands, so it has answered the client hello and the handshake by then, and closing the link ends the
channel with that protocol's own alert (`DtlsPort::forget_peer`). Where `fin` says nothing that
alert is all that is said: the peer reads the link's end, as over `tls/`, and no Close of the
session. Where a Close is written it goes sealed, ahead of the alert. The alert is one datagram, sent
once: where it is lost the peer waits its time out as over `udp/`. zenoh-pico dials no `dtls/`
endpoint.

The log of a build that has one says both ends of it. The listener tells a link it has no face for
by its peer's locator and by the count of links the session takes, at the first and at each doubling
(`link from tcp/10.0.0.4:40001: the session does not take it: none of the 10 links it takes is free;
1 so far`). A link past the count its address states is told in the same words and as rarely, by the
address and its `max_links` (`... the session does not take it: none of the max_links 2 of
tcp/0.0.0.0:7447 is free; 4 so far`), each address counting its own. The end of any other handshake
of a link taken off a port is told by its peer too (`link from tcp/10.0.0.4:40001: its handshake
ended: handshake_unanswered`).

The node that dialled tells each of its tries by the endpoint's row of its config (`dial 0:
handshake_closed_by_peer`, or `handshake_link_lost` where the link's end is all it reads). `dial` is
said of those endpoints alone: one attached apart from the config is `named 0`, and a group whose
join did not open is `group` and its row.

### 3.2 What a client of zenoh-pico does with it

A client of zenoh-pico that lost its link opens again by a task of its own
(`Z_FEATURE_AUTO_RECONNECT`), and the two values end that task differently:

- A Close in place of the InitAck is a message it did not expect
  (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
  `if ((_Z_MID(iam._header) != _Z_MID_T_INIT) || !_Z_HAS_FLAG(iam._header, _Z_FLAG_T_INIT_A)) {`):
  it answers `_Z_ERR_MESSAGE_UNEXPECTED`, whatever reason the Close names. That is none of the
  errors the task tries again on (`vendor/zenoh-pico/src/net/session.c` @
  `ret == _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED || ret == _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY) {`),
  so it ends there (`vendor/zenoh-pico/src/net/session.c` @
  `_Z_ERROR("Reopen failed, will not retry");`), and its session stays without a link when the
  listener has room again.
- The stream's end alone is `_Z_ERR_TRANSPORT_RX_FAILED`
  (`vendor/zenoh-pico/src/transport/common/rx.c` @ `_Z_ERROR_LOG(_Z_ERR_TRANSPORT_RX_FAILED);`),
  which is one of them: the task dials again a second later
  (`vendor/zenoh-pico/src/net/session.c` @ `_Z_DEBUG("Reopen failed, next try in 1s");`), for as
  long as it is refused, and is taken once there is room.

A Close in place of the OpenAck does neither. The client notes the message it did not expect and
takes the link for open all the same (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`// THIS LOG STRING USED IN TEST, change with caution`): its open answers success, and its task ends
as one that succeeded (`vendor/zenoh-pico/src/net/session.c` @ `_Z_DEBUG("Reconnected successfully");`).
The first read of the session finds the link's end, which starts the task anew, and that dials at
once (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `f._fut_fn = _z_client_reopen_task_fn;`). A
listener that refused each of its dials there would have it dial with no pause for as long as it is
refused. So a full address refuses at the InitSyn, as a full session does. A client refused behind
its InitAck, since the last place went meanwhile, dials once more and is refused at its InitSyn. A
second link to a node the session holds still reads its Close there: under `close-with-reason` a
client of zenoh-pico that dials again before the lease of its old link ended dials with no pause
until that lease ends. Under `fin` it reads the stream's end and waits a second between its dials.

Of several locators it dials, one that answers with a Close is enough to end the task where no other
opens (`vendor/zenoh-pico/src/net/session.c` @ `return last_non_retryable_ret;`). So
`close-with-reason` serves peers that read the reason, and `fin` serves clients of zenoh-pico that
are to come back by themselves. Over `udp/`, where `fin` says nothing, such a client reads no answer
for its handshake's time (`vendor/zenoh-pico/src/transport/common/rx.c` @
`ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;`), which is one of the errors it tries again on, and is
taken as well.

## 4. Costs

Four bytes on the stack at the refusal; no table, row or allocation. A build whose log is told
keeps one count for the session and, with `link-capacity`, one in each listened port's row.

## 5. Tests

- `wz-capi-coop` `listen`: `a_full_listener_tells_a_refused_connection_why_where_the_policy_says`
  (the bytes a refused peer reads under each value), `a_connection_past_max_faces_is_closed_unread`
  (`fin`, with its control), `a_link_to_a_node_the_session_holds_is_refused_as_the_link_refusal_policy_says`
  (the admission's refusal of a stream),
  `a_connection_refused_with_a_reason_is_told_and_over_in_the_turn_that_refuses_it` (each of the
  three bounds: the Close read behind a late message, no wait and no place held, and no InitAck ahead
  of it past a count), `a_link_past_the_count_its_address_states_never_comes_up` (the last place taken
  between the InitAck and the OpenSyn), `a_link_refused_over_datagrams_reads_what_the_link_refusal_policy_says`
  (each refusal of a link of datagrams, and the same datagram sent again),
  `a_pico_client_refused_over_datagrams_is_taken_once_there_is_room` (the redial of §3.2 over
  `udp/`), `a_node_refused_beside_its_old_link_dials_again_and_waits_out_no_handshake`
  (what the refused node does with it, as a client and as a peer).
- `wz-capi-coop` `psk_sessions`: `a_full_dtls_listener_under_fin_says_only_that_the_channel_ends`.
- `wz-capi-coop` `link_unplaced`: what the log says of a refused link at the listener and at the
  node that dialled, by the faces of the session and by the count of an address, and of a handshake
  that ended at either.
