# The lower tester's adapter control port

Status: accepted by the coordinator on 2026-12-22, with the conditions in the section on decisions.

## What is asked

Three test purposes need the lower tester (LT) to act on its link, or to observe it, in a way
that no message on the link says:

- TP-BATCH-1 (`conformance/suite/purposes/transport.toml` @ `id = "TP-BATCH-1"`): the LT writes
  one batch as two writes, split inside the second Push.
- TP-LEASE-1 (`conformance/suite/purposes/transport.toml` @ `id = "TP-LEASE-1"`): the
  implementation closes the link once the lease has run out, so the LT must see the link close.
- TP-KA-1 (`conformance/suite/purposes/transport.toml` @ `id = "TP-KA-1"`) needs the same
  observation as a failure branch: a close while KeepAlives are expected fails the purpose.

## Why this is not TMP

TMP is the LT talking to the upper tester (UT), and its channel is never the test link
(`conformance/suite/tmp.toml` @ `which is never the test link's interface`;
`conformance/suite/pixit.toml` @ `distinct_from = "X-TEST-LINK-INTERFACE"`). The UT sits above the
implementation's API and never sees the wire. It cannot split a write it does not make, and it
cannot see a close on a socket it does not own. The LT makes the writes and holds the socket, so
TMP v2 does not change. The directive goes from the LT's test component to the LT's own system
adapter.

The test profile already has the door. A system port of a configuration crosses the SCE runtime's
system adapter, which takes an event schema's message as its value beside a codec's message as
its octets:

- `vendor/sce/docs/SCE_TEST_PROFILE.md` @ `| The SUT's side of a mapped port |`
- `vendor/sce/backends/rust/runtime/src/test/run.rs` @ `pub trait SystemAdapter: Send {`
- `vendor/sce/backends/rust/runtime/src/test/crossing.rs` @ `pub enum Crossing {`

TTCN-3 suites call such a port the adapter control port. What crosses it is recorded and replayed
like any other crossing (`vendor/sce/backends/rust/runtime/src/test/recorder.rs` @
`pub struct RecordingAdapter {`), so a split or a close is part of the trace, and a replay
reproduces the verdict.

## The port and its messages

Each LT component has a third port, `ac`, beside `ut` (TMP) and `link` (wire). Its configuration
maps it to a system port `ac`. A component that has several links has a port for each link it needs
one of, named after the link: `ac_lt1` is the port of `lt1`.

The messages are event schemas, shaped like the TMP documents: one union per direction, one
record per message, and names in lower-case words joined by hyphens. They are declared in
`conformance/suite/ac.toml` in `tmp.toml`'s format. `crates/wz-conformance-suite` generates
`conformance/suite/ac/*.scxml` from that file and holds the documents to it, as it does for `tmp/`.
They need no codec, because they never leave the LT's process.

Out, from the LT to the adapter:

- `split-next-write { first-octets: uint16, gap-us: uint32 }`: the adapter writes the next message
  the component sends on `link` as two writes. The first is the first `first-octets` octets,
  counted from the first octet of the length prefix. The second is the rest, `gap-us` microseconds later. Nagle's
  algorithm is off, so the two writes leave as two segments. A `first-octets` of 0, or one not
  less than the message's octet count, sends nothing and is a dynamic error. (`at` would be the
  shorter name, but the TTCN-3 export reserves it.) A split still held when the
  link closes is dropped.

In, from the adapter to the LT:

- `link-closed { how: enum { eof, reset } }`: the implementation closed the link.
  - `eof` means a read found the end of the stream, inside a message or between two.
  - `reset` means the stack ended the connection abnormally: ECONNRESET, or any other error a
    read gives.

  The message is delivered at the instant the adapter saw the close, which the adapter announces
  through `next_input`. After it, a send on `link` is a dynamic error.

Nothing else is added until a purpose needs it.

### Joining writes

TP-OPEN-3 (`conformance/suite/purposes/transport.toml` @ `id = "TP-OPEN-3"`) needs the OpenAck and what
the LT sends behind it to be there together when the implementation reads. Two sends are two writes,
and which of them an implementation finds in one read is the hosts' to choose. So the LT has one more
message out:

- `join-next-write { more: uint8 }`: the adapter holds the next message the component sends on `link`
  until `more` others were sent after it, and writes them all as one write. A `more` of 0 is a dynamic
  error. While a message is held, so are a split, a join and an end of the link, and a run that ends
  then has the messages that were not written among its faults. A datagram carries one message, so a
  join on a multicast group is a dynamic error too.

Whether the implementation reads the octets of one write at once is still its own choice: one that
reads each batch by its length does not. The purpose asks the same of both.

### Holding the reading

TP-FRAG-18 (`conformance/suite/purposes/transport.toml` @ `id = "TP-FRAG-18"`) needs the
implementation to give a message up between two of its Fragments, which it does where its link takes
nothing more. Nothing the LT sends brings that about; the LT not reading does. So the LT has one more
message out:

- `hold-reads { step: enum { begin, end } }`: from `begin` on, the adapter reads at most the message
  its reader waits for already, and what the implementation sends stays in the line. At `end` it
  reads on, and hands what the line held in its order. A hold of a multicast group is a dynamic error.

How much the line takes is the implementation's host's choice: it takes octets from its writer for
several segments before the LT's host has room for them, megabytes over loopback. The end
`accepts-narrow` of a configuration keeps that small from the LT's side alone: its listener asks for
a small receive buffer and, where the host has the option, states a segment of 536 octets, the least
every host takes. On a host without that option a case has to write more before its link is full, and
one that sees no message given up ends inconclusive.

### Ending the link

TP-CLOSE-9 (`conformance/suite/purposes/transport.toml` @ `id = "TP-CLOSE-9"`) needs a link that ends
with no Close on it, as when the program of a peer is gone. No message on the link says that, so the LT
has one more message out:

- `close-link { how: enum { eof } }`: the adapter ends the link, and the implementation reads the end
  of the stream after all it was sent before. No `link-closed` follows, since the implementation
  closed nothing. A later send on the link, and the end of a multicast group, are dynamic errors. How
  it ends is a field because SCE makes no record of a message that has none; a reset would be its
  second value.

### An adapter that does not carry one out

A case names what it asks of the adapter (`crates/wz-conformance-run/src/catalog.rs` @
`pub asks_adapter: Vec<String>,`), by the messages of `ac.toml` its component sends, so a test system
sees before a run which cases an adapter that lacks one can not ask. An adapter given a message it does
not know carries nothing out: the run ends with no verdict, as a failure of the test system that names
the message (`crates/wz-conformance-lt/src/adapter.rs` @ `Unsent::Unknown(message.type_name()`).

## The implementation side

The implementation needs nothing new: no API, no UT request and no build switch. Both directives
act on the LT's own socket.

### A split write

A stream receiver reads the length, then reads until it holds that many octets. Upstream zenoh
does this in `io/zenoh-transport/src/unicast/link.rs` @
`self.link.read_exact(&mut len, priority).await?;`. zenoh-pico does it in
`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `to_read = _z_read_stream_size(&ztu->_common._zbuf);`,
where it reads again while it holds less than `to_read`. So a batch that arrives in two segments
is one batch on both, and TP-BATCH-1 observes its two samples.

Upstream's tests do not split a batch on purpose. The nearest tool they have is a TCP relay that
re-writes what it reads (`io/zenoh-transport/tests/unicast_unresponsive_peer.rs` @
`async fn spawn_stallable_proxy(`). The adapter is that relay's write side, with the split point
chosen.

### A link close

Upstream closes the link on lease expiry without a Close message:

1. the RX task bails (`io/zenoh-transport/src/unicast/universal/link.rs` @
   `bail!("{link}: expired after {} milliseconds", lease_tracker.timeout().as_millis());`);
2. the transport drops the link (`io/zenoh-transport/src/unicast/universal/link.rs` @
   `.del_link(Link::new_unicast(&rx.link, priorities, reliability))`);
3. the link is closed with no reason (`io/zenoh-transport/src/unicast/universal/link.rs` @
   `self.link.close(None).await`; `io/zenoh-transport/src/unicast/link.rs` @
   `pub(crate) async fn close(&self, reason: Option<u8>) -> ZResult<()> {`).

zenoh-pico sends Close with the reason EXPIRED first
(`vendor/zenoh-pico/src/transport/unicast/lease.c` @
`_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`;
`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`return _z_unicast_send_close(ztu, reason, false);`).

Upstream's own tests see the close through the manager's list of transports
(`io/zenoh-transport/tests/unicast_openclose.rs` @
`// Verify that the transport has been closed also on the router`). That list belongs to the API.
A conformance LT has only the wire, so it sees the close as an end of stream or a reset on its
socket, as the relay above does (`io/zenoh-transport/tests/unicast_unresponsive_peer.rs` @
`Ok(0) | Err(_) => break,`).

### TP-LEASE-1

After the LT's OpenAck, the LT sends nothing. It starts two timers from module parameters
(`durationexpr` of the SCE test profile, P7): the lease less X-TIMER-TOLERANCE-MS, and the lease
plus it. The branches are:

- a Close with reason EXPIRED (5), or a KeepAlive, on `link`: keep waiting, because both
  implementations conform;
- `link-closed` on `ac` before the early timer: fail;
- `link-closed` between the two timers: pass;
- the late timer expiring: fail.

### TP-KA-1

The LT states a lease longer than the case, so the implementation keeps the link by the lease it
stated itself, the shorter of the two. The LT sends a KeepAlive for each batch it reads and nothing
else, so the implementation has no cause to end the link: which lease it ends the link of a silent
peer by is asked by another case. The LT starts a timer of T-LEASE divided by T-KA-PER-LEASE, plus
X-TIMER-TOLERANCE-MS, at its OpenAck and again at each batch, and one of three times T-LEASE once.
The branches are:

- a batch on `link`: start the first timer again, and note a KeepAlive;
- `link-closed` on `ac`, or the first timer expiring: fail;
- the second timer expiring: pass where a KeepAlive came, and inconclusive where other messages kept
  the link.

## Where the code goes

- `conformance/suite/ac.toml` and the generated `conformance/suite/ac/` documents. The generator
  and its check go in `crates/wz-conformance-suite`, beside its `tmp` one.
- The LT system adapter goes in `crates/wz-conformance-lt`, which is host only and has `std`. It
  implements `SystemAdapter` for three system ports:
  - `link`: TCP, dialling or accepting as `configurations.toml`'s `end` says, or the multicast
    group of an `end` `group`, whose datagrams cannot be split;
  - `ut`: the TMP channel, framed as `tmp_stream_frame`;
  - `ac`: the state above.
- No crate of wz held an LT system adapter before this one, so it is where every case's wire and
  TMP are mapped, not only these two directives.
- The executor that selects a case, checks its PIXIT and runs it over that adapter, or over the
  record of an earlier run, goes in `crates/wz-conformance-run`, a library a test system calls.
- The UT crates, `wz-conformance-ut` and `wz-conformance-ut-c`, do not change.

## Decisions and conditions

- `gap-us` is a field of `split-next-write`. A case can still take its value from a module
  parameter, so a PIXIT item can supply it on top of the field.
- There is at most one `ac` port per link.
- `wz-conformance-lt` adds no CI job and no leg. It is a workspace member, so the workspace test
  layer that already runs every member's tests runs its tests too.
- The adapter's own tests write a split over loopback TCP and assert, byte by byte, that nothing
  past octet `first-octets` reaches the peer before the gap has passed. Other tests cover a link closed by
  `eof` and one closed by `reset`.

## Steps

1. `crates/wz-conformance-lt`: the stream link. It frames batches by the length prefix, makes the
   split write and classifies the close, with tests for each. It links nothing of SCE yet.
2. `ac.toml` and the generated `ac/` documents. Then the `SystemAdapter` over the stream link,
   the TMP channel and `ac`, on a clock that maps the run's logical instants to the wall clock.
