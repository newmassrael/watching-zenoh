# Declaration sync and send: the verdicts, item by item

This note judges, before any code, eight behaviours of declaration sync and of sending that a
comparison target has and wz has not, and fixes the vehicle each one gets. The rule is the one
every preset follows: where the pinned upstream (zenoh-pico, zenoh-c and zenoh at 1.10.2) does the
behaviour, wz's preset of that original is wrong without it and is fixed where the preset's
behaviour lives; where no upstream does it, it is a deployment's choice and enters as one named
policy of `deploy/wz-config.toml`, its `default` zenoh-pico's value, so a build that names
nothing behaves as zenoh-pico and a build whose domain keeps that value alone holds no byte of
the other. No item adds a wire dialect.

## 1. The verdicts

zenoh-c opens its sessions through zenoh, so its column is zenoh's in every row. The upstream
lines each cell rests on are in section 2, by item.

| # | Behaviour | wz now | zenoh-pico | zenoh | Verdict | Vehicle |
|---|---|---|---|---|---|---|
| 1 | A reliable put whose congestion control is `block` and that reaches more than one link goes to all of them or to none, without the publish asking. | All or none only where the publish asks and `multi-route-atomic-tx` lets it. | No. | No. | Comparison target only. | Policy `multi-route-atomic-implicit`, `off`. |
| 2 | A key expression's declaration goes only to the links whose peer asked for key expressions matching it; every other link is sent the whole key. | Every link is told every key the session declares. | No. | Yes toward a node the session stands north of; a node north of it is told every key it is sent by id. | Defect of the zenoh and zenoh-c presets toward a south node; on every link, comparison target only. | Policy `key-declaration-demand`: `every-link` (zenoh-pico), `south-on-interest` (zenoh, zenoh-c), `on-interest`. |
| 3 | The declarations a link comes up with leave as one batch, and the peer's `DeclareFinal` of the initial interest is that link's receipt of the sync. | The replay is one turn, each declaration a frame of its own; the peer's Final is noted per link. | One frame per declaration; the peer's Final is read and dropped. | Batches as its transport does any queue, a timing and no contract; the peer's Final is noted per face. | Comparison target only: the receipt is there, the batch is a choice. | Policy `declaration-sync-batch`, `off`. |
| 4 | Until a link's receipt (item 3) is read, the link is sent only declarations and Interests: a put, a get, a reply and a reply's Final for it wait. | Sent at once. | Sent at once. | Sent at once, a face whose initial interest is open being sent every put; only the open waits, for the peers it dials, which wz's open already honours. | Comparison target only. | Policy `declaration-sync-hold`, `off`. |
| 5 | When a new member joins a group, the session tells the group its tokens and key declarations again. | Told once, as made; a member that asks with an Interest is answered from the tables. | No: a new member pulls with an Interest of its own. | No: a new member is a face told nothing. | Comparison target only. | Policy `group-join-replay`, `off`. |
| 6 | A group carries publications alone: no Request, Response or ResponseFinal, and no Declare or Interest sent on it; of what a member declares only its tokens are read; a key on it is always whole. Or its query plane alone is off. | One switch for the whole build per plane (`query`, `queryable`); `multicast-declarations` off sends no key declaration and no Interest on a group, and every other declaration still goes. | One switch for the whole build per plane. | No switch per transport. | Comparison target only. | Policy `group-planes`: `all` (zenoh-pico), `no-queries`, `data`; under a build whose domain keeps `data` alone the group's Interest state, its declaration replay and its key ids hold no byte. |
| 7 | Under the key-id dictionary: a link names a key by an id only once its peer is known to hold the entry, by the longest entry it holds, and by the whole key where the peer subscribed to a wildcard by its whole text; each declared peer is allowed its own keys. | The cheapest of id, id and rest, and literal, every entry assumed held by every peer; the per-peer allowance is built and no engine reads it. | No dictionary. | No dictionary. | Comparison target only. | Policy `key-id-choice`: `cheapest`, `as-peer-holds`; the allowance read by the closed key set (`key-set` `closed`). |
| 10 | A flush of the program's batch window returns once the window's frames are written to the socket, and answers the write's failure. | Returns once the frames are handed to the link, which owes the socket what it did not take, and answers success. | Writes the batch before it returns, a short write on a stream being a failure. | No program batch window. | Defect of the zenoh-pico preset. | Fixed in the pico ABI's batch doors. |

Items 8 and 9 of the same survey are other lanes' (the link write filters and the result codes).

## 2. The lines each verdict rests on

1. zenoh-pico writes to each peer in turn and goes on past one whose write failed
   (`vendor/zenoh-pico/src/transport/common/tx.c` @
   `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`). wz's decision of all or
   none is `crates/wz-session-core/src/atomic_tx.rs`.
2. zenoh's session hands a key expression it declares to its own router
   (`zenoh/src/net/routing/dispatcher/face.rs` @
   `register_expr(&self.tables, &mut self.state.clone(), m.id, &m.wire_expr);`), which declares it
   to a face where the face's region is the north one or one of the face's Interests asked for key
   expressions matching it (`zenoh/src/net/routing/dispatcher/resource.rs` @
   `face.remote_key_interests.values().any(`), and otherwise names the key whole. A peer puts a
   client in a south region of its own and a router puts a peer or a client there
   (`zenoh/src/net/runtime/region.rs` @
   `fn compute_auto_region(mode: WhatAmI, remote_mode: WhatAmI) -> ZResult<(Region, Bound)> {`).
3. zenoh-pico tells a new peer each declaration in a send of its own
   (`vendor/zenoh-pico/src/session/interest.c` @
   `_Z_RETURN_IF_ERR(_z_interest_send_decl_subscriber(zn, 0, peer, NULL));`). zenoh's pipeline
   batches what is queued (`io/zenoh-transport/src/common/pipeline.rs` @
   `if !self.batching || $msg.is_express()`). wz notes the peer's Final per link
   (`crates/wz-session-core/src/session_actions.rs` @ `pub fn note_peer_final_in(`).
4. zenoh sends a put to a face whose initial interest is open
   (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
   `tracing::debug!(dst = %face, dst.has_unfinalized_initial_interest = true);`), and its open
   waits for the Finals of the peers it dials (`zenoh/src/net/protocol/gossip.rs` @
   `let wait_declares = self.wait_declares;`).
5. zenoh-pico's new group member asks (`vendor/zenoh-pico/src/net/session.c` @
   `ret = _z_interest_pull_resource_from_peers(zn);`), and its push to a new peer is a unicast
   link's alone (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
   `(void)_z_interest_push_declarations_to_peer(`). zenoh makes a new member a face with no
   primitives (`zenoh/src/net/routing/gateway.rs` @ `Arc::new(DummyPrimitives),`).
6. The two planes are one policy, one word per session for what its groups carry. zenoh-pico's
   switches are the build's (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
   `#define Z_FEATURE_QUERY @Z_FEATURE_QUERY@`).
7. wz's dictionary and its forms are `crates/wz-session-core/src/shared_key_ids.rs`, the
   allowance `crates/wz-session-core/src/key_allowance.rs`; neither original has a dictionary.
10. zenoh-pico's flush writes the batch under the transmit lock and answers the write
    (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_flush_buffer(ztc, peers);`),
    and a stream that took less than the batch fails it (`vendor/zenoh-pico/src/link/link.c` @
    `if (link_is_streamed && wb != n) {`).

## 3. Order

Defects first, each red before its fix: 10, then 2. Then the policies, one change each with the
pair of tests that name its values: 1, 3, 4, 6, 7. Item 5 lands on the group lane's step that
takes the reads out of the group's notes, whose answer to a member it extends.
