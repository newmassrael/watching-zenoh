# The NICs a cooperative link sits on

Status: in progress, 2026-12-14.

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

On `None` a rule that restricts applies to the link: a downsampling or low-pass rule narrowed by
`interfaces` (`wz-router-core/src/interceptor/downsampling.rs`,
`a_rule_narrowed_to_an_interface_is_fail_closed_on_an_unknown_subject`) and a deny rule. An allow
rule does not (`wz-access-control/src/lib.rs`,
`a_narrowed_allow_admits_no_face_it_cannot_judge`). So on the cooperative engine a deny rule
narrowed to one NIC denies on every NIC, an allow rule narrowed to one NIC allows on none, and a
deny meant for a unix socket, a vsock or a serial link is never left out. That is a defect of the engine, not a policy: the facts exist on the host and the engine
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
   method, `interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool`: it hands
   `each` every NIC that holds `address` and says whether it could answer, and its provided
   answer is `false` (undetermined). It takes no heap and no feature, so a stack without an
   allocator answers it too; a link collects the names under the engine's `link-interfaces`
   feature, which only a build with a reader of them turns on (`interceptors`, the zenoh-c ABI's
   and the Rust API's link facts), and a build without it keeps one `static` subject per kind and
   spends nothing: the pico ABI, whose `z_link_interfaces` answers none as zenoh-pico's does, asks
   no stack and holds no name after its open. The
   unspecified address is on every NIC, as upstream reads it. A stack that knows answers from its
   own table:
   `wz-runtime-posix`'s sockets from the interface walk on Unix and the adapter table on
   Windows, `wz-session-lwip`'s from the netif. The slot profile has no `LinkSubject` and gains nothing.
3. **A link resolves its subject once, when it is made, and keeps it.** A stream link reads its
   socket's ends and `local_interfaces` where the link is made (a dial's completion, an accept)
   and keeps the `LinkSubject` beside its framing; `link_subject` lends that field. A datagram
   link does the same at its bind, and a lane of a listener's socket bound on every address at
   the lane's making, from `local_toward(peer)`. This keeps the per-message read a field read,
   as `BoxedLinkDriver::link_subject` requires, and matches upstream, which resolves the names
   when the link is made (`io/zenoh-link-commons/src/unicast.rs` @
   `impl Eq for LinkUnicast {}`). The `static`
   subjects per kind go; the kind stays `LinkProto::kind`.
4. **The addressless families state upstream's answers**, as the tokio engine does
   (`addressless_link_subject`): `unixsock-stream/` and `unixpipe/` `Some([])`, `vsock/`
   `Some(["vsock"])`, `serial/` the device's last path component and none for pins. These need
   no stack: they are the link's own.
5. **A group link keeps no subject on the cooperative engine**, since nothing there reads one.
   A group's records are handed to its face unjudged (`DirectSink::judges`,
   `wz-capi-coop/src/engine/direct.rs`), as upstream's access control makes no interceptor for
   a multicast transport (`zenoh/src/net/routing/interceptor/access_control.rs` @
   `Transport Multicast is disabled in interceptor`), and what a session sends to a group asks
   no gate, which each unicast link is given (`egress::gate`). The tokio engine keeps one
   (`Session::set_group_link_subject`, `wz-runtime-tokio/src/session/mod.rs`, a method of its
   session and not of the session core) because its `govern_multicast` opt-in judges a group's
   traffic by it. The group subject from `#iface=` comes to the cooperative engine with a
   govern-multicast lane of its own, the one that reads it (section 5). A member's link reports no NIC,
   `Some([])`, on both engines, as upstream reports a multicast link
   (`io/zenoh-link-commons/src/lib.rs` @ `pub fn new_multicast(link: &LinkMulticast) -> Self {`,
   `interfaces: vec![]`), whatever `#iface=` the group was joined on.

What does not change: the rules read the subject as they do now (`LinkTx::with_subject`), a
rule narrowed by `interfaces` on a link whose stack cannot answer still applies unless it is an
allow (fail-closed), and a build without `alloc` keeps no subject.

## 4. Steps, each a branch and a commit with its tests

| step | what | tests |
|---|---|---|
| i1 | the three constructors in `wz-session-core/src/link.rs`; `wz-runtime-tokio/src/link_interfaces.rs` calls them | the tokio engine's subject tests unchanged (`a_group_link_is_on_the_interface_it_was_joined_on`, `wired_link_subject_names_the_vsock_pseudo_interface`); a unit test per constructor, `None` kept apart from `Some([])` |
| i2 | `interfaces_of` on both socket traits, provided `false`; links keep the subject made at their making; the addressless families' stated answers | a link over a socket that answers `["lo"]` reports it; one over a socket that answers nothing reports `None`; a unix-socket link reports `Some([])`, a vsock link `["vsock"]`, a serial device link its name |
| i3 | `wz-runtime-posix` answers from its interface walk on Unix and its adapter table on Windows | a TCP and a UDP link over loopback report the loopback NIC; the walk's answer for the unspecified address is none |
| i4 | `wz-session-lwip` answers from the netif | a link bound to a netif's address reports that netif's name |
| i5 | no group subject on the cooperative engine (3.5); a member's link snapshot reports `Some([])`, upstream's `vec![]`, read off the member and off its row | a member's link, joined with `#iface=lo`, reports `Some([])` from its snapshot and from its row; a unicast link's row still reads `None` |
| i6 | an access rule narrowed by `interfaces` on the cooperative engine | a deny rule narrowed to the loopback NIC denies a put over loopback and leaves a rule narrowed to another NIC unapplied, as on the tokio engine |

i1 comes first since i2 calls its constructors; i3 and i4 are independent of each other
after i2; i6 needs i3.

## 5. Governing a group

The lane 3.5 names: a session's traffic policy held to its groups, by a group subject made from
`#iface=`. A design only; each step in 5.4 is a branch once it is approved.

### 5.1 What upstream does

- The routing layer asks every interceptor factory for a group's chains, as it asks for a
  unicast transport's: an egress chain for the group's sender and an ingress chain for the face
  of each member (`zenoh/src/net/routing/dispatcher/face.rs` @
  `.filter_map(|itor| itor.new_transport_multicast(&mux.handler))` and
  `.filter_map(|itor| itor.new_peer_multicast(transport))`). The seam exists; only the debug
  logger answers it (`zenoh/src/net/routing/interceptor/mod.rs` @
  `tracing::debug!("New peer multicast {:?}", transport);`), and it is commented out of the list.
- The four factories a configuration makes (`mod.rs` @
  `res.extend(acl_interceptor_factories(config.access_control())?);` and the three beside it)
  answer `None` to both: access control (`access_control.rs` @
  `Transport Multicast is disabled in interceptor` and `Peer Multicast is disabled in interceptor`),
  downsampling, low-pass and the QoS overwrite (`downsampling.rs`, `low_pass.rs`,
  `qos_overwrite.rs`, each @
  `fn new_peer_multicast(&self, _transport: &TransportMulticast) -> Option<IngressInterceptor> {`
  returning `None`, and its `fn new_transport_multicast` the same).
- So a zenoh 1.10.2 node that states `access_control`, `downsampling`, `low_pass_filter` or
  `qos/network` holds none of them to a multicast group, in either direction, and says so at
  debug level only. Its rules could not name a group by its NIC either: a multicast link's
  `interfaces` is `vec![]` (`io/zenoh-link-commons/src/lib.rs` @
  `pub fn new_multicast(link: &LinkMulticast) -> Self {`). zenoh-c's policy is zenoh's;
  zenoh-pico has none.

Holding a group to the policy is therefore wz beyond upstream, and its default is upstream's:
off. The tokio engine has it as a host opt-in (`InterceptorConfig::govern_multicast` under
`access-acl-multicast`, `wz-runtime-tokio/src/session/mod.rs` @
`let config = if Tp::acl_group_link(&self.transport).is_some() && !config.govern_multicast {`).
This is the cooperative engine's, stated as a policy of the catalogue (5.3), not as a field of
one engine's config.

### 5.2 The group subject and where it is judged

The subject:

- A group is judged by the link it runs over, as on the tokio engine:
  `LinkSubject::group(LinkKind::Udp, group.iface(), resolve)` (i1): kind `udp`, the NIC an
  `#iface=` names as written, the NICs that hold an address it names, and `None`
  (undetermined, so every rule narrowed by `interfaces` but an allow applies) where the locator names none,
  since the kernel's route chooses then and nothing here reads it.
- It has no zid, user or certificate. A member's zid is the one its JOIN states and no
  handshake checks, so a rule naming it would admit or deny by a claim; a rule scoped by a zid,
  a user or a certificate never matches a group, as on the tokio engine.
- The address is resolved by the transport: `GroupTransport`
  (`wz-runtime-coop/src/group_transport.rs`) gains `interfaces_of(&self, address, each) -> bool`,
  provided `false`, as the socket traits did in i2. `HostGroupTransport` answers with its
  socket's (`DatagramSocket::interfaces_of`, the host's walk, i3), an image's group transport
  from its netif (i4). `false` leaves the address undetermined.
- It is made at each join of the group, when the transport is seated, and kept in the group's
  row beside the join's cells, so a rule reads a field per message; a rejoin makes it again, as
  each link makes its own (3.3). A build without the capability keeps none, as now.
- It is the group's subject, not a member's: a member's link snapshot still reports `Some([])`
  (3.5), which is what an ABI lists of the member, as upstream lists a multicast link.

Where it is judged, each at the point a unicast face already has:

- Ingress: a member's record is judged under the session's lock by the session's ingress rules,
  where a link's is (`DirectSink::admit`, `ingress::admission`). `DirectSink::judges` answers
  for a governed group as for a link, and `GroupReplies::ingress_peer` lends a peer whose zid
  and user are none and whose link subject is the group's. The key is resolved over the group
  face's tables (`governed_key`); one that does not resolve is denied, as on a link.
- Rate limits: one chain for the group, kept in its row, and not one per member. Upstream's
  group transport is one face and keeps no state per member; a table per member is one that
  grows with every zid a sender states, and a limit per member would be one its sender chooses.
- Egress: the group's send part (`GroupTx`) is given a chain of the egress rules at the join,
  as each link is given its gate at its making (`LinkMaking::tell_made`, `egress::gate`), and
  every send it writes asks it before it reaches the stage: a put (`GroupTx::publish`), a query
  (`GroupFace::ask`), a reply (`StageReplies`), and the Declare and Interest the session tells
  the group. The QoS overwrite rewrites a put and a query there. A refused send is not written,
  and is answered as a link's gate refusal is.
- A node: its router holds no group face yet (`engine/router_role.rs` @
  `type GroupTx = Infallible;`, `docs/design/router-on-coop-engine.md` section 2), so no point
  judges its groups. An open of a node that states the policy on and joins a group is refused by
  the policy's name, rather than opening a node that enforces nothing where it was told to. The
  refusal goes when the router holds group faces (T4), whose chains then read the same policy.

### 5.3 The policy

| field | value |
|---|---|
| id | `govern-multicast` (`CONFIG_WZ_POLICY_GOVERN_MULTICAST`) |
| kind, default | bool; `off` on every original, as no upstream installs a policy on a group |
| capability | `access-acl-multicast`: implies `interceptors` and `multicast-transport`, ABIs core and c, default off, off upstream. Without it the policy has only `off`, and a document that states `on` is refused by its key |
| scope, binding, mutability | `session`, `open`, `fixed`: every group of the session, decided at its open |
| wire | `visible`: a governed group is not sent what the egress rules refuse |
| upstream | Installs no access control, downsampling, low-pass or QoS overwrite on a multicast group, in either direction (`zenoh/src/net/routing/interceptor/access_control.rs` @ `fn new_transport_multicast`), so a policy written for a node's unicast sessions leaves its groups alone. |

Off, a group's records are handed unjudged and its sends ask nothing, as today. On, the
session's traffic policy holds its groups by the subject of 5.2; on with no rule stated, there
is nothing to judge and no chain is made.

The policy is the one holder of the fact: `SessionPolicy::govern_multicast`, stated where every
catalogue policy is (the document's policies, the image's Kconfig, the ABI's config). The field
`InterceptorConfig::govern_multicast` goes, and whatever builds a group's chains reads the session
policy instead: the cooperative engine's group (5.2), and on the tokio engine its session's install
and its router's `mcast_governed`. A traffic policy then holds only rules, so no statement can be
read by one engine and dropped by another, and no open has two values to reconcile. The demo's
`access.govern_multicast` key (`wz-ap-demo/src/sessions_access.rs`) states the policy.
A session that states rules and joins a group it does not govern says so once at its open
(`diag_warn!`), from the decision the tokio engine prints (`group_policy_notice`,
`wz-router-core/src/interceptor/mod.rs`), with the policy's name in its text.

The cargo feature is `wz-capi-coop`'s `access-acl-multicast` (`interceptors`, `group` and
`wz-router-core/access-acl-multicast`); the c ABI's feature of the capability forwards to it.
Everything it adds is under that feature, so a build without it compiles none of 5.2.

### 5.4 Steps and tests

| step | what | tests |
|---|---|---|
| g1 | the policy and the capability in `deploy/wz-config.toml`, generated; the feature | `the_govern_multicast_policy_is_off_on_every_original` (`SessionPolicy::of_original` of each); `a_document_that_governs_groups_is_read_into_the_session_policy`; without the feature, `a_build_without_group_governance_refuses_a_document_that_asks_for_it`, by its key |
| g2 | the group subject: `GroupTransport::interfaces_of`, its host and netif answers, the row keeping the subject of each join | `a_group_joined_on_a_named_nic_is_judged_on_that_nic` (`#iface=lo`); `a_group_joined_on_an_address_is_judged_on_the_nics_that_hold_it`; `a_group_joined_without_an_iface_is_on_an_undetermined_nic` (`None`); `a_transport_that_cannot_answer_leaves_an_address_undetermined`; i5's member snapshot test unchanged |
| g3 | ingress: `judges`, `ingress_peer`, the group's rate chain | over a loopback group: `a_policy_does_not_govern_a_group_unless_the_session_asks`; `a_governed_group_drops_a_denied_inbound_key` (an allowed key still heard); `a_rule_scoped_to_udp_governs_the_group_and_one_scoped_to_tcp_does_not`; `a_rule_narrowed_to_the_groups_nic_governs_it_and_one_narrowed_to_another_does_not`; `a_rule_naming_a_members_zid_never_matches_the_group`; `a_governed_groups_rate_limit_is_the_groups_not_each_members`; `a_unicast_face_beside_a_governed_group_is_judged_as_before` |
| g4 | egress: the chain of `GroupTx` | `a_governed_group_is_not_sent_a_denied_key`; `a_governed_group_is_not_asked_a_denied_query`; `a_reply_on_a_denied_key_is_not_sent_to_the_group`; `a_denied_declaration_is_not_told_to_the_group` (under `multicast-declarations` on); `an_ungoverned_group_is_sent_what_the_egress_rules_deny`; with `access-qos-overwrite`, `a_put_the_overwrite_governs_leaves_on_the_group_with_the_qos_it_gives` |
| g5 | the open: the node's refusal and the notice; the config field removed, its readers on the policy | `a_node_that_governs_its_group_opens_under_the_policy` (a node opens under the policy, its router judging the group); `a_policy_left_off_beside_a_group_is_said_once` (the decision, by its inputs); the tokio engine's group tests read the policy where they set the field (`a_policy_does_not_govern_a_group_unless_the_host_asks` and the rest of `multicast_glue.rs`) |

g1 comes first since every other step reads the policy; g2 before g3 and g4, which read the
subject; g5 last. g3 and g4 run in the forms `interceptors` with and without
`access-acl-multicast`, so the refused and the ungoverned cases are each a build's own.
