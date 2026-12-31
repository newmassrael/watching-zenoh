# Two groups of a session on one port

Status: reference, 2026-12-08.

How wz joins, or refuses, a second multicast group on a port another joined group holds; the code
and its tests (section 4) own the behaviour.

## 1. What upstream does

Upstream's UDP multicast link makes two sockets a group: a unicast one it sends from, and one it
reads every member's datagrams on. The second is bound on the family's unspecified address and
the group's port, "so we can join and read from multiple multicast groups"
(`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
`// Bind the socket: let's bind to the unspecified address so we can join and read`), with `SO_REUSEADDR` everywhere and
`SO_REUSEPORT` on unix (`multicast.rs:295-303`). The bind is the same on every platform: no
branch binds a group's socket on the group's address. So a host hands each socket bound on a port
the datagrams of every group joined on that port, and upstream refuses no second group on a port
another group is on: each of its group transports then reads the other group's datagrams.
Upstream's multicast manager makes no check either (`io/zenoh-transport/src/multicast/manager.rs` @
`pub async fn open_transport_multicast(`).

A group's `#join=` key joins more groups on the same socket (`multicast.rs:315` and the joins
after it), so one socket bound on the group's own address would drop the datagrams of the groups
`#join=` adds. wz binds a socket for each of them where the host can
(`docs/design/pico-session-groups.md`, section 4).

## 2. What wz does

Two answers, by build:

- `group-shared-port` (wz-own, off by default): each group's link over the host's sockets reads
  the address each datagram was sent to and keeps its own group's, so two groups on one port are
  joined side by side (`HostGroups::tells_groups_apart`).
- Otherwise the later group on an earlier one's port is refused. This refusal is a wz extension:
  upstream has none.

The refusal is made in the joiner, at the join, before the host or the program is asked, over the
session's rows of groups, which keep the port each group's first join was given beside the
group's endpoint and are handed to the joiner at each join
(`wz_runtime_coop::group_transport::JoinedGroup`). The same record gives a group named on port 0
the port its first join was given when it is joined again. Both joiners read it:

- the host's (`wz_capi_coop::host_group::HostGroups`), which refuses only in a build that holds
  more than one group (`multicast-beside-unicast`);
- the program's transport (`wz_runtime_coop::app_link::AppLinks`), which tells no datagram's
  destination, so the refusal always stands over it.

A group is keyed by its endpoint as read, so two endpoints that state the same group and keys are
one group: the second is a join of it again and is not refused, as upstream refuses neither. Port
0 is on no other group's port; the port a port-0 group was given is that group's.

The record is a table of one place for each group a session joins at most, each the endpoint's
text and its port, so a join copies its text into a place and allocates nothing: the host's
joiner holds one place for each group the session's plan counts (`GROUP_FACES`), the program's
transport one for each task cell (`MAX_TASKS`). A first join past the table is refused as
`LinkOpenError::Exhausted`, which the session's own bound on its groups reaches first.

## 3. How it reads

The refusal is `LinkOpenError::GroupPortShared`, of the group's row
(`OpenError::Group`). It is permanent for the session, so the open's listen retry does not try
it again (`Core::join_group_face`). Where the open goes on without a group it could not join, the
group is passed over, as any refused group is.

- zenoh-pico ABI: `z_open` answers `Z_ERR_CONFIG_INVALID_VALUE`, as the tokio engine answered a
  shared port; any other refused group link is `Z_ERR_TRANSPORT_OPEN_FAILED`.
- zenoh-c ABI: a refused group is `Z_ENETWORK`, as before.

The joiner already holds each group's port, so the open's body keeps no table of ports and makes no
check of its own.

## 4. Tests

- `wz_runtime_coop::group_transport::tests::a_group_on_a_port_another_joined_group_is_on_is_refused_unless_told_apart`
- `wz_capi_coop::host_group::tests::a_group_on_a_joined_groups_port_is_refused_before_the_host_is_asked`
- `wz_capi_coop::tests::group::a_group_on_an_earlier_groups_port_is_refused_where_the_links_tell_them_apart_by_nothing`
- `wz_capi_pico::session::coop_open_refusal_tests::two_groups_on_one_port_are_an_invalid_config_value`
