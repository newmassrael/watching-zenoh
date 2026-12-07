# The NICs a cooperative link sits on

What a link reports of itself to a connectivity plane (`BoxedLinkDriver::link_subject`,
`crates/wz-session-core/src/link.rs`) carries the names of the NICs its local address sits on
(`LinkSubject::interfaces`). An access rule, a downsampling rule and a low-pass rule narrowed by
`interfaces` read them, and so do the link facts an ABI lists (zenoh-c's link info). This note
is the design of that answer on the cooperative engine. It is a row of `tokio-engine-exit.md`
3.8 (row 21).

## 1. What the engines answer today

| link | tokio engine | cooperative engine |
|---|---|---|
| `tcp/`, `tls/`, `udp/` unicast, `ws/`, `quic/` | the NICs of the socket's local address, read once when the link is made (`wz-runtime-tokio/src/link_interfaces.rs`, `ip_link_subject`); `None` when the address could not be read | `None` for every link: the subject is one `static` per kind (`LinkProto::subject`, `wz-runtime-coop/src/session_drive.rs`; `StreamEnds::subject`, `WsFraming::subject`, `stream_link.rs`, `ws_link.rs`) |
| `udp/` group | the `#iface=` the group was joined on: a name as written, an address resolved, none `None` (`multicast_link_subject`, set by `Session::set_group_link_subject`) | no group subject is set |
| `unixsock-stream/`, `unixpipe/` | `Some([])`, upstream's `vec![]` | `None` |
| `vsock/` | `Some(["vsock"])`, upstream's pseudo-interface | `None` |
| `serial/` | the device's name, none for pins (`serial_interface_names`) | `None` |

`None` is the fail-closed reading: a rule narrowed by `interfaces` applies to the link
(`wz-router-core/src/interceptor/downsampling.rs`,
`a_rule_narrowed_to_an_interface_is_fail_closed_on_an_unknown_subject`). So on the cooperative
engine a deny rule narrowed to one NIC denies on every NIC, an allow rule narrowed to one NIC
allows on every NIC, and a rule meant for a unix socket, a vsock or a serial link is never left
out. That is a defect of the engine, not a policy: the facts exist on the host and the engine
does not ask for them.

## 2. Who knows the answer

The NICs of an address are a fact of the network stack the socket lives in, not of the session
and not of the engine:

- a POSIX host knows them from its interface table, which `wz-runtime-posix` already walks
  without an allocator of its own (`interfaces.rs`, `InterfaceTable`, the walk that reads
  `indices_of_address`); a Windows host from its adapter table, by adapter name, as
  `wz-host-net`'s Windows `interface_names_for` reads it;
- an lwIP stack knows them from its `netif` list (the netif whose address the socket is bound
  to, named as lwIP names it, `netif_index_to_name`);
- a link over a transport the application supplies, or a test double, does not know them.

The engine composes links over any of those stacks (`StreamSocket`, `DatagramSocket`), so the
question belongs on the socket, answered by the stack that made it. Resolving it in
`wz-capi-coop` through `wz-host-net` would be right on a host and wrong on every image, and
would pull a host crate under the engine's links.

## 3. The design

1. **The subject's shapes live in the session core.** `LinkSubject` gains the three
   constructors the tokio engine spells today in `link_interfaces.rs`: an IP link's (a kind and
   the resolved names, `None` passed through), a group's (a kind, the `#iface=` and a resolver
   for an address in it), an addressless link's (a kind and its stated names). They are pure;
   the resolution is the caller's. The tokio engine calls them until T9 deletes it, so both
   engines spell one answer.
2. **The socket answers its NICs.** `StreamSocket` and `DatagramSocket` gain one provided
   method under `alloc`, `local_interfaces(&self) -> Option<Vec<String>>`, whose provided
   answer is `None` (undetermined). A stack that knows answers from its own table:
   `wz-runtime-posix`'s sockets from the interface walk on Unix and the adapter table on
   Windows, `wz-session-lwip`'s from the netif. The slot profile has no `LinkSubject` and gains nothing.
3. **A link resolves its subject once, when it is made, and keeps it.** A stream link reads its
   socket's ends and `local_interfaces` where the link is made (a dial's completion, an accept)
   and keeps the `LinkSubject` beside its framing; `link_subject` lends that field. A datagram
   link does the same at its bind, and a lane of a listener's socket bound on every address at
   the lane's making, from `local_toward(peer)`. This keeps the per-message read a field read,
   as `BoxedLinkDriver::link_subject` requires, and matches upstream, which resolves the names
   when the link is made (`io/zenoh-link-commons/src/unicast.rs:112-118`). The `static`
   subjects per kind go; the kind stays `LinkProto::kind`.
4. **The addressless families state upstream's answers**, as the tokio engine does
   (`addressless_link_subject`): `unixsock-stream/` and `unixpipe/` `Some([])`, `vsock/`
   `Some(["vsock"])`, `serial/` the device's last path component and none for pins. These need
   no stack: they are the link's own.
5. **A group link's subject is set where the group is joined**, from its `#iface=`, through the
   session core's `set_group_link_subject`, with the address form resolved by the stack's
   socket answer of the address the membership was installed on.

What does not change: the rules read the subject as they do now (`LinkTx::with_subject`), a
rule narrowed by `interfaces` on a link whose stack cannot answer still applies (fail-closed),
and a build without `alloc` keeps no subject.

## 4. Steps, each a branch and a commit with its tests

| step | what | tests |
|---|---|---|
| i1 | the three constructors in `wz-session-core/src/link.rs`; `wz-runtime-tokio/src/link_interfaces.rs` calls them | the tokio engine's subject tests unchanged (`a_group_link_is_on_the_interface_it_was_joined_on`, `wired_link_subject_names_the_vsock_pseudo_interface`); a unit test per constructor, `None` kept apart from `Some([])` |
| i2 | `local_interfaces` on both socket traits, provided `None`; links keep the subject made at their making; the addressless families' stated answers | a link over a socket that answers `["lo"]` reports it; one over a socket that answers nothing reports `None`; a unix-socket link reports `Some([])`, a vsock link `["vsock"]`, a serial device link its name |
| i3 | `wz-runtime-posix` answers from its interface walk on Unix and its adapter table on Windows | a TCP and a UDP link over loopback report the loopback NIC; the walk's answer for the unspecified address is none |
| i4 | `wz-session-lwip` answers from the netif | a link bound to a netif's address reports that netif's name |
| i5 | the group subject from `#iface=` on the cooperative engine | a group joined with `#iface=lo` reports `["lo"]`; one joined by address reports the NIC that holds it; one with no `#iface=` reports `None` |
| i6 | an access rule narrowed by `interfaces` on the cooperative engine | a deny rule narrowed to the loopback NIC denies a put over loopback and leaves a rule narrowed to another NIC unapplied, as on the tokio engine |

i1 comes first since i2 and i5 call its constructors; i3 and i4 are independent of each other
after i2; i6 needs i3.
