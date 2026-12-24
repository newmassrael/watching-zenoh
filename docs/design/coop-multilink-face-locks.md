# Multilink on the cooperative engine under the face's locks

Status: design, 2026-12-07.

Read on `af0d8d67c9` (4.1 of `docs/design/coop-fanin-message-cost.md`, queued).
Nothing here is built. It serves row 17 of `docs/design/tokio-engine-exit.md` section 3.8, whose
state reads: waits for 4.1, "after its lock structure, in a form whose join does not make the
session's lock hold every face (`wz_face_joins` makes a threads build `wz_one_lock` today)".
Sections 1 and 2 are read off the code, file:line on that commit.

## 1. Today

`crates/wz-capi-coop/build.rs` sets `wz_face_joins` for `transport-multilink` with `listen` and
without `router`, and then `one_lock = threads && (!face_locks || face_joins)`. So a build that can
join takes the one-lock form for every face, not only for the faces that joined a link: every row's
step and send under the session's lock, no send place of a face's own (`wz_one_send_place`), no
plans (`wz_plans`), no leaders (`wz_leaders`) and no Pushes handed apart (`wz_pushes_apart`). If
`wz-zenoh`'s `engine-coop` turned `transport-multilink` on as it stands, every cooperative session
of that build would read in that form, whatever its `max_links`: the convoy 4.1 takes away comes
back for every message.

The reason the build script and section 3.3 of the exit note give: a joined row's actions hold the
face's kernel (`bind_kernel`, `engine/direct.rs:5183`), and a send of the face picks a link by
`select_link` (`wz-session-core/src/transport_tx.rs:1241`, `:1977`) and writes on another row's
link, which the face's locks (`Confined<UnderFaceLocks>`, `src/form.rs:346`) do not cover.

## 2. What the face's locks have to cover once a link joins

Read value by value, in the form of the face's locks (`UnderFaceLocks`), with one face `F` whose
kernel the actions of a joined row `J` hold.

| what | who reaches it once `J` joined `F` | held by | sound as it stands |
|---|---|---|---|
| the kernel's values held by the read slot: `held_answer`, the four ext chains, `auth` (`session_actions.rs:1110-1148`) | a handshake alone (`drive.rs:615-671`, `write_control`'s Init and Open arms); a link's handshake runs on its own kernel and is bound to the face's only once over (`direct.rs:5102`) | no reach after the join | yes; the lockset check (`OwnerHeld`, debug `std`) holds the multilink tests to it |
| the kernel's values held by the face's send place: `egress_reply_gate`, `egress_gate` | the face's sends; `J` is no face (no leg, no hold of its own) and its records go to `F` (`direct.rs:5224`), whose sends take `F`'s place | `F`'s place | yes |
| the kernel's values held by the session's lock: `declaration_cache`, `declaration_sync`, `node_ids` | as before | the session's lock | yes |
| the kernel's values with a lock of their own or atomic: `facts` (`OwnLock`), the conduits (under the face's place, which the read's own sends take too), `OutOfBand` (`R::Local`, a lock under `HeldByThreads`), the receive SN words (`sn.rs:665`, a compare-and-swap), `PeerRx`, `LinkSet` (`std::sync::Mutex`) | both reads at once, both faces' sends | their own | yes |
| the wire | `J`'s read (keep-alive, close) and `F`'s sends routed onto it | the stream's transmit half, held per write (`wz-runtime-coop/src/stream_link.rs:1413`, `TxHalf::hold`) | yes: one read and the senders of one place, as a face's own link has today |
| the join's read of `F`'s actions (`direct.rs:5141`) | `J`'s look | the session's lock: `F` is found by its record's placed wire (`:5129`), and a face's parts go only after its record let go of its wire under that lock (`drop_recorded_link`'s assertion, `:3617`) | yes; the comment cites the one-lock form and is restated |
| **`J`'s link bytes** | `F`'s sends, through the `LinkTx` of the `LinkState` `select_link` chose, which resolves `J`'s gate (`RowPlace::resolve`, `wz-session-core/src/row_link.rs:604`) | `F`'s place; but `J`'s link goes under `J`'s slot and `J`'s place (`direct.rs:4955-4985` -> `:3590`, `FaceSite::empty_or_next`) | **no**: `RowGate::place` (`row_link.rs:397`) lets the bytes go only under a holder that excludes every resolve; `J`'s place excludes none of `F`'s |
| **the peer's naming kept for Pushes handed apart** (`KeptNaming`, `wz-session-core/src/pubsub/in_place.rs:131`) | `F`'s read and `J`'s read, each its own copy | each read alone | **no**: a copy holds "until that read reads a record that is no Push", on the ground that the peer's aliases are written only by that link's records; with two links the peer declares on either, so one read's copy outlives an alias the other read changed |

Two rows are not sound in the face's locks; every other value already has one holder.

## 3. The structure

**S1. A joined link goes under its face's send place.** The bytes of a link that joined a face are
let go of only under a hold of that face's place, beside the link's own slot and place: then no send
of the face holds a resolve of them. A joined row's look whose link is over (`EndFlags::over`) takes
the place of the face it joined before the session's lock, as a look that owes a placing takes its
own place first (`direct.rs:8521`, `places_first`), and the loss drops the link under it. The order
is the locks' order (`HoldRank`): the joined row's slot, the face's place, the session's lock. No
thread waits for a joined row's place, which no send takes, so the wait closes no cycle. Where the
look finds the link over only under the session's lock (asked to end after the look began), the
loss tries the face's place; a place held leaves the drop owed, the row's next look taking the
face's place first and paying it before anything else, before a link is placed in the row again.
At the session's end (`let_go_link`, `direct.rs:11989`), which holds the seat and each slot but
not the session's lock, a joined row's drop waits for its face's place.

**S2. One link of a face keeps the peer's naming; two keep none.** A Push is lent over a kept copy
only while its face reads over one link; a face that holds a joined link, and a joined row, hand
every Push with the peer's side held, as the locked path does. The test is one load of the face's
count of links (`kernel_holds`), in a build with joins and Pushes handed apart alone.

**S3. The build script.** `one_lock = threads && !face_locks`: joins no longer choose the form. A
target without the face's locks keeps the one-lock form, joins or not, where S1 and S2 are
unneeded (one lock holds every value) and are not built: a cfg of their own, joins in the form of
the face's locks.

**S4. The router.** A router build joins links as any build with `listen` does, and its open
takes `max_links` above one. The router writes a face's legs through the face's own place with
nothing of the session held; under S1 a joined link's bytes go only under that place, so those
writes need nothing more. What the router is told of a join is upstream's: a transport adds the
link to the one it holds (`io/zenoh-transport/src/unicast/universal/transport.rs` @
`async fn add_link(`) and routing is told nothing of it (`zenoh/src/net/primitives/demux.rs` @
`fn new_link(&self, _link: Link) {}`). The joined row is handed to the router beside the face it
joined (`RouterInbound::register_joined`, `CoopEngine::hold_joined_in_router`): what it reads is
routed as the face's, a shared-memory slice it carries is acknowledged through its own session,
and its reads wait on the face's gate, against which the router counts what the link fed it. The
link leaving the face is let go of (`RouterInbound::deregister_joined`); a face whose own link
went goes on over the joined one and stays held. Tests: `tests::router_role`,
`a_joined_link_is_routed_as_the_face_it_joined` and
`a_joined_link_lost_leaves_the_router_routing_over_the_face`; the join suites
(`tests::multilink_offer`, `tests::multilink_join`) are built with the router role too.

## 4. Steps and what judges them

| step | what | where | judged by |
|---|---|---|---|
| M1 | S1, S2, S3 | `wz-capi-coop`: `build.rs`, `engine/direct.rs`, `engine/pinned.rs`, `src/tests.rs` (the form's test) | the multilink join suite (`tests::multilink_join`, 15 tests) in the form of the face's locks under the lockset check; two new tests: a joined link lost while another thread's send holds the face's place is let go of only after that send lets go, and a Push on a joined link after the peer redeclared its alias on the other link reaches the subscriber under the new key |
| M2 | `engine-coop` turns on `wz-capi-coop/transport-multilink`; the open's refusal goes | `wz-zenoh` (`Cargo.toml`, `coop_engine` and its tests), row 17 of the exit note | a cooperative test of two links to one peer, both ends' `max_links` 2; after the T7 rows the exit note's branch carries land |

Size: every line of S1 and S2 is under the cfg of joins in the face's locks, so a build without
`transport-multilink` changes by 0 bytes. A multilink build moves from the one-lock form to the
face's locks, a different body; its size is measured, not estimated, at M1.

Throughput: the fan-in of `coop-fanin-message-cost.md` section 1 on a build with `transport-multilink`,
before M1 (one lock) and after, `max_links` 1; after M1 it is to read as the build without the
feature does.

**Measured (2026-12-07).** Release, `listen,query,queryable,transport-multilink`, the two-peer
fan-in of `src/tests/listen_host.rs` at 200,000 puts, fifteen runs a form in three alternating
sittings on one host. Before M1 (the one lock): median 0.87 M msgs/s, range 0.59 to 0.99 M.
After M1 (the face's locks): median 0.91 M msgs/s, range 0.48 to 1.21 M. A rank-sum test reads
U = 119 of 225: within this host's noise. In the same sittings, the same fan-in without
`transport-multilink`, before and after section 4.1 of the fan-in note: median 0.93 M against
0.94 M (U = 131 of 225), and with `read-team` 0.80 M against 0.83 M (U = 138 of 225). The
multilink build reads as the build without the feature does.

## 5. Not claimed here

- That no other value of the session core is reached by two rows of one face: the table above is
  read from the fields of `SessionCore` and `LinkState` and the takers named; the lockset check
  over the join suite is what judges it.
- Anything of section 4.3 of the fan-in note (the read team's ownership of faces, another lane's):
  under it the thread that owns a face would own the rows that joined it, which S1 does not need.
