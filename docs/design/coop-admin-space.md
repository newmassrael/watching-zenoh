# The runtime admin space on the cooperative engine

Status: reference, 2026-12-08.

The cooperative engine answers the runtime admin space with upstream's keys and the same
characters in each reply, as zenoh 1.10.2 answers it. Its queryable is on `@/<zid>/<whatami>/**`
(`zenoh/src/net/runtime/adminspace.rs` @
`wire_expr: [&root_key, "/**"].concat().into(),`). The documents come from `wz-admin`. This file states
how the engine reads them off its tables and where it differs from upstream on purpose.

## Entity legs

The legs are `subscriber`, `queryable`, `token`, `publisher` and `querier`
(`crates/wz-capi-coop/src/admin_space/entities.rs`). Each key is
`@/<zid>/<whatami>/<kind>/<key>`. Each reply body is upstream's `Sources` JSON:
`{"routers":[..],"peers":[..],"clients":[..]}`.

The merge follows upstream's `Tables::sourced_*` (`zenoh/src/net/routing/dispatcher/tables.rs` @
`pub(crate) fn sourced_subscribers(&self) -> HashMap<Arc<Resource>, Sources> {`):

- Each source has a region:
  - the session's own entities are the `Local` region;
  - a face's region comes from its peer's role and the bound the peer announced.
- Each region has a hat, chosen as `zenoh/src/net/routing/gateway.rs` @
  `(_, WhatAmI::Peer) => Box::new(hat::peer::Hat::new(region)),` chooses it.
- Each hat puts a source in its own bucket:
  - the client hat by the face's role;
  - the broker hat under `clients`;
  - the peer hat under `peers`.
- Regions are merged in their index order. For a south-bound region, each subscriber, queryable
  and token also gets the node's own zid, in the bucket of the node's mode (`add_north_source`).
- `publisher` and `querier` list the Interests that each face keeps:
  - the client hat keeps none;
  - an Interest from a router, or from a north-bound face that is not a peer, is not kept, as
    `zenoh/src/net/routing/dispatcher/interests.rs` @
    `if region.bound().is_north() && !self.state.whatami.is_peer() {` refuses both.

## A CURRENT-only Interest in subscribers

Upstream refuses an Interest that asks for the CURRENT subscribers or queryables alone
(`zenoh/src/net/routing/dispatcher/interests.rs` @
`if msg.mode == InterestMode::Current`). It sends no reply and no
`DeclareFinal`, and never registers the Interest among a face's remote interests
(`zenoh/src/net/routing/hat/peer/interests.rs` @
`self.face_hat_mut(ctx.src_face).remote_interests.insert(`). Its admin space therefore never lists
such an Interest as a publisher.

The cooperative engine lists it the same way: none. A linked peer's Interest gets a row only
when it asks for the FUTURE subscribers (`SubscriberPeer::take_link_interest`). A test holds
this: `a_links_current_only_interest_is_answered_and_listed_by_no_key` in
`crates/wz-session-core/src/session_tables/tests.rs`.

On the wire the engine still answers such an Interest, with the current declarations and the
`DeclareFinal`. This difference is deliberate. A zenoh-pico peer that reaches no router asks
about its write filter's subscribers with a CURRENT-only Interest
(`vendor/zenoh-pico/src/net/filtering.c` @
`uint8_t flags = interest_flag | _Z_INTEREST_FLAG_RESTRICTED | _Z_INTEREST_FLAG_CURRENT;`). A
zenoh-pico peer answers that Interest, so the
zenoh-pico preset must answer it too. A peer of upstream's zenoh never sends one.

## The zenoh crate's session

The zenoh crate's session on this engine (`engine-coop`) declares the same space where its
document enables `adminspace`. It answers under what the session's configuration holds at each
query (`AdminSpace::answer_stated`), as upstream's runtime reads the permission there. A write
under the space's `config/**`, which the session applies when its document grants the write
permission (`crates/wz-zenoh/src/api/runtime_admin.rs`), is therefore what the next `config`
answer reports. The `plugins` key is not answered: this engine runs no plugin.

## Not yet listed

These are open parity debts of the zenoh preset, in the order they will be paid:

- the declarations of a group's members;
- a peer's querier Interests, which the engine keeps no row of;
- the aggregated keys that `aggregation/subscribers` and `aggregation/publishers` name.

Upstream's router hat is not modelled, because the engine runs no router.

## The session leg

Every open of a build whose own gets reach its queryables (`local-queryable`) declares the two
queryables upstream's session declares (`zenoh/src/api/admin.rs` @
`pub(crate) fn init(session: WeakSession) {`), complete and
session-local, whatever the document says of `adminspace`. Each answers the session's transports
and links in upstream's JSON; a link's key is the hash std's `DefaultHasher` gives upstream's
`Link` (`zenoh/src/api/admin.rs` @
`fn ke_link(link: &Link) -> OwnedKeyExpr {`, `zenoh/src/api/info.rs` @
`pub struct Link {`). A group member's
link is told by its ends as the session reports them, this node's end being the group's locator,
as the zenoh-c ABI's link doors report it; upstream's names its own send socket, so a member's
link key differs from upstream's.

Where the session's own subscribers are delivered its puts (`local-subscriber`), each transport
that comes is put under its key and then each of its links, and each that goes is deleted, its
links first, on the session alone, as upstream's session publishes its transport and link events
(`zenoh/src/api/admin.rs` @
`// Subscribe to transport events and publish them to the adminspace`). A transport lost with its last link (a lease that ran out,
a link that broke, a peer's Close of the link alone) tells that link and then the transport
(`io/zenoh-transport/src/unicast/universal/transport.rs` @
`pub(crate) async fn del_link(&self, link: Link) -> ZResult<()> {`); one closed whole (this side's
close, the peer's Close of the session, a send that failed) tells the transport alone
(`:154-176`). The face's Down carries which: the session notes a transport closed whole as it
reads the Close or makes it (`SessionLinkActions::closed_whole`), and the engine copies that
onto the face's row as the face goes (`FaceSnapshot::closed_whole`). A group's member tells its
transport alone, as upstream's group tells no link
(`io/zenoh-transport/src/multicast/transport.rs` @
`pub(super) fn del_peer(&self, locator: &Locator, reason: u8) -> ZResult<()> {`).
