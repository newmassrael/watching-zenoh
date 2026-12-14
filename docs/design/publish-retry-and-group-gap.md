# A publish's bounded retry on the cooperative engine, and a reliable gap on a group

Status: design, 2026-12-02. Two policies the cooperative engine (the release form of the pico C
library) does not carry out today: `publisher-admission-retry` (a publish refused by the engine,
and no door of the pico ABI to state one) and `reliable-gap-reconnect` (TCP never jumps, and the
group path does not read the policy). Both are measured in `docs/link-policy-effects.md`.

## 1. What is asked

- A pico program on the release library states a bounded retry for a put that no link has room
  for, and the cooperative engine carries it out as the tokio engine does
  (`wz_session_core::admission_retry`).
- A forward jump of a group member's reliable sequence number, under `reliable-gap-reconnect`
  other than `off`, ends that member's session with this node, and the member is admitted again
  at its next JOIN, as a unicast link that ends this way is opened again.

## 2. The member: `zext_retry_t` (pico ABI, `publish-retry`)

A retry is the `retry` member of each write's options (`docs/design/zext-conventions.md` N1,
`crates/wz-capi-pico/src/publication.rs`), a bundle every write's options struct carries:

```c
/* A bounded retry of a write that no link has room for (policy
 * publisher-admission-retry): a bundle, with no struct_size of its own. */
typedef struct zext_retry_t {
  uint32_t attempts;  /* further passes after the first; 0 for no retry */
  uint32_t delay_us;  /* the wait before each further pass, in microseconds */
} zext_retry_t;

/* in zext_put_options_t, zext_delete_options_t, zext_publisher_put_options_t
 * and zext_publisher_delete_options_t: */
  zext_retry_t retry;  /* all zero for none */
```

- **The bundle** has no `struct_size`: the options struct that carries it is the sized one
  (`crates/wz-capi-pico/src/sized_in.rs`), and a member added later is a member of that struct.
  No padding: two `uint32_t` on every target.
- **A `retry` of no attempts states no retry**, whatever its delay, and so do NULL options; the
  call is then its upstream twin's (`z_put`, `z_delete`), as a set of no slot is for the links.
- **Each member is taken whole**, so nothing of a stated retry is refused for its value. The wait
  is the program's in microseconds (`wz_platform::os::pause_us`): a host sleeps at least that
  long, on Windows below a millisecond by a high-resolution timer made for the sleep, since
  `Sleep` counts milliseconds; a platform whose own sleep counts milliseconds rounds up. A delay
  of none gives the processor up once and offers the frame again at once. No bound is made of the
  count and the delay together: the program that states both states how long its put may take.
- **A wait ends as late as the host's timer does.** Linux adds the calling thread's timer slack,
  50 us unless the program set another (`prctl(2)` @ `PR_SET_TIMERSLACK`; none for a thread of a
  real-time class), and the thread's wake. The thread is the program's, so the library leaves its
  slack as it finds it: a program that wants a shorter wait sets it on the threads it publishes
  from. 101 pauses each on one Linux host at the default slack
  (`wz-host-sync`'s test `a_pause_is_as_long_as_it_asks`, which prints them):

  | Asked | Shortest | Median |
  |---|---|---|
  | 0 us (a yield) | | 0.15 us |
  | 1 us | 10.97 us | 52.5 us |
  | 100 us | 109 us | 151 us |
  | 999 us | 1,003 us | 1,051 us |
  | 1,000 us | 1,005 us | 1,052 us |

  Windows is not measured: that its wait below a millisecond is the timer's and not `Sleep`'s is
  read from the code alone, and the same test prints the reading there once it runs on a host.
- **The doors** are `zext_put`, `zext_delete`, `zext_publisher_put` and `zext_publisher_delete`,
  in a build with publish-retry or publication-options (and switch-doors for `zext_put`); a
  retry stated in a build without publish-retry is `ZEXT_ERR_UNSUPPORTED`, nothing sent.
- **The order of the refusals** is the links' (`crates/wz-capi-pico/src/link_sets.rs`): the
  value first, whatever the session (the options' size rule); then a NULL session `Z_ERR_NULL`; then the session's own
  `publisher-admission-retry`, as its open resolved it, off `ZEXT_ERR_POLICY_OFF`; then an engine
  that cannot carry the retry out `ZEXT_ERR_UNSUPPORTED`. The payload and the options' moved
  values are consumed on every path, as `z_put` consumes them, and a refusal sends nothing.
- **The answer** of a write that states a retry and that nothing took, no link having had room on
  any pass, is `ZEXT_ERR_BUSY` (`FanoutError::RetrySpent` from either engine), the session and its
  links as they were: the program asked for the frame to be offered again and is told it was not
  taken. Where another link, a group or a subscriber of the session took it the answer is `Z_OK`,
  as a drop on one link of several is, and a write that states no retry is told nothing of a
  congestion drop, as zenoh-pico's is not. The doors whose contract is zenoh's answer as before:
  `wz-zenoh`'s publish is `Ok`, and `wz_capi_c_publish` `Z_OK`.
- **The write's congestion control does not limit it**: a retry stated on a droppable write is
  carried out, the frame dropped on a link only after its last pass.
- **A declared publisher** states a retry per put, as a session's put does, in the options of
  its own two doors: the publisher in the session's place in the order above (`Z_ERR_NULL` for a NULL
  publisher, `Z_ERR_SESSION_CLOSED` for one undeclared or dropped, as zenoh-pico's own put).
  Its block holds the engine and not the session, so the publisher keeps, from its declaration, whether its session's `publisher-admission-retry` is on: one bit of the word it
  keeps its QoS and its encoding in (`PublisherBits`, the encoding's id narrowed from 22 bits
  to 21, past the 17 an encoding and its schema's mark take). The policy stands for the
  session's life, so the bit is the policy, read with no lock and by either engine. A retry
  stated on a put whose options carry nothing else rides on options made for it, so the put
  goes the general way and not the plain way the publisher's filter keeps.
- **A chain longer than a link's queue** is refused on that link by name: no send that may not
  wait begins such a chain (`TransportTx::admit_chain`), so a retry could reach that link only
  by waiting for room, the wait it was stated to replace. Nothing is sent on that link, and the
  engine answers `FanoutError::RetriedChain`, which the doors answer as `ZEXT_ERR_UNSUPPORTED`;
  a link offered the put before it in the same pass keeps what it took, as a link whose send
  failed does without a retry. A chain the queue holds whole is offered as a frame is.
- **Capability.** `publish-retry`, a capability of its own (2026-12-03; first laid under
  `switch-doors`, the capability of the other publish statements), so a program that retries a
  publish states no set of links to have it; its feature list selects the cooperative engine's
  `admission-retry` (section 3).

## 3. The cooperative engine carries a retry out

The passes are the tokio engine's (`crates/wz-capi-core/src/faces.rs` @ `fn admission_passes(`),
the decision kept in `wz_session_core::admission_retry` so both engines read one rule
(`RetryPasses`):

- The first pass offers the frame to every face the take that decided the put found up, without
  waiting for room (`SessionLinkActions::offer_push_qos`, the probe stage with no waiting send
  behind it). A link whose send declines the lent form (a build that counts its publications,
  `transport-stats`, writes a delete or a put with metadata only as the owned message) is
  offered the owned message, again at the probe stage
  (`SessionLinkActions::try_send_network_message_qos`), built again on each pass. A chain of
  fragments longer than the link's queue is refused on that link (section 2).
- Each face is retried on its own. When some face had no room, the publisher waits `delay_us`
  with nothing of the session held and has every link write what it owes under a take of the
  session. It then offers the frame again to the faces that had no room and to no other.
  - A face that took the frame is not offered it again, so none gets it twice.
  - A face that took the frame does not end the retry of a face that had none: upstream's router
    sends each face its own push and judges a face's congestion on that face's queue alone
    (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
    `if dst_face.primitives.send_push(msg, reliability) {`).
  - After `attempts` further passes, a face that still had no room is not sent the frame. The
    answer is `Ok` where something took it and `RetrySpent` where nothing did, and the session
    stays open.
  - An earlier form of this rule ended the publish once any face took the frame, so that the
    frame would not go twice to that face. The pass after the first already reaches the faces
    that had no room alone, so that coupling only made one face's congestion decide another's.
- An all-or-none publish (`multi-route-atomic-tx`) keeps retrying every face together. A pass in
  which some face had too little room gives every promise back and sends nothing, so a further
  pass asks every face again and nothing can reach a face twice. The form binds the faces
  together by its definition.
- A face that fails ends the publish with its failure, as without a retry. A droppable put whose
  face's send place another send holds is answered by the queue profile as without a retry.
- The groups' rows and the session's own subscribers are sent the put once, as now: a group's
  stage queues what it is handed, and the retry is a statement about the links' room.

Which faces still owe the frame is a set of the face table's places on the publisher's stack
(`FaceSlots`, the set a droppable publish's drops are kept in), filled by a pass with the faces
that had no room and read by the next. A column of the face table would serve one publish at a
time: two publishers on two threads retrying at once would write each other's marks. No list is
made on the heap, and the pass after the first still visits only faces the take found up, a set
of the same kind the take reads onto the publisher's stack (`Session::faces_reached`), with the
face's `up_from_take` passing over a link placed after the take.

**Where.** The arm whose faces' legs are sent apart (`wz_face_places`) of a build that takes
faces on its ports (`listen`), the release form: that is where a link's owed bytes are written
by a take (`write_owed_now`). The feature is `admission-retry` (the session core's
`publish-statements` and `tx-probe`). Every other arm and build refuses a stated retry by name
(`StatementNotHonoured::AdmissionRetry`), and so does a session whose policy is off.

## 4. A reliable gap on a group

The group's receive is the session core's walks (`multicast_rx`), shared by the tokio and the
cooperative engines. The dispatcher's SN gate already tells a forward jump from the next frame
(`sn::RxAdmit::Gap`) and admits both.

- `MulticastDispatcher::ingest_frame_by_src_qos` and `ingest_fragment_by_src_qos` answer
  `FrameIngest::ReliableGap` and `FragmentIngest::ReliableGap` for a jump on the reliable
  channel (the frame's SN taken as the baseline, the lease refreshed, as an admitted frame's).
- The walks read the session's `reliable-gap-reconnect` (`MulticastParams::policy`) through
  `sn::reacts_to_gap`. A group member's declarations have no end the walks see, so
  `until-declarations-synced` and `until-declarations-synced-when-begun` act as `always`, as
  the policy's text says of an engine that reports no such end. Under `off` a gap is admitted as
  before.
- Reacting, the walk lets the member go as a member whose JOIN changed the group's terms is let
  go of: its chains aborted, the departure told as `MulticastPeerLost` with the new reason
  `MulticastPeerLostReason::ReliableGap`, what it declared retracted; the frame that showed the
  jump is dropped. The member's next JOIN admits it again (`MulticastPeerArrived`), and its later
  frames are read from the SN that JOIN states.
- **The declarations again.** zenoh-pico asks nothing of a member that arrives on a group. A
  member let go for a gap held declarations this node has now retracted, so the cooperative
  engine owes the group the asks a join of the group makes, its members' keyexprs and the tokens
  of the session's liveliness subscribers, once that member arrives again: the join's cells keep
  the zids of the members let go for a gap (as many as the group's member table holds), and the
  arrival of one of them owes the asks again (`GroupFace::renew_asks`). The read's turn makes
  them through the row's send place (`CoopEngine::ask_group`); in the round's form
  (`wz_round`), where each group's session is a task, the join's event closure notes the members
  and the round's bookkeeping asks (`Core::ask_group_for_keyexprs`).
- **The filters again.** The same return asks again what each write filter asked the group at
  its declaration: its members' subscribers or queryables on the filter's key, by the id the
  filter spent (`WriteFilterRow::group_ask_id`), its key named as the tables name it
  (`SessionTables::filter_wire_of`). A matching listener's own filter asks no group; under
  `write-filter-scope = off` nothing is asked, as at the declaration.

## 5. A gap on a unicast link

`drive::refuse_frame` ends a link whose reliable channel jumped, under the same policy, and the
cooperative engine redials a link it dialled. TCP does not jump, so the measured scenario on TCP
(S3) is unchanged; a datagram link reaches the gate.

## 6. Left as they are

- A retry on the arms that keep one send place (`wz_one_send_place`), keep the round
  (`wz_round`), dial alone, or take groups and no ports: refused by name
  (`wz_capi_coop::CARRIES_ADMISSION_RETRY` is false there).
- The tokio engine's group asks nothing again after a gap; it is not the C library's engine.
- A join again (the group's link lost and joined) asks a write filter's Interest nothing again:
  each member sees a new JOIN and declares to it as to every new peer.
- The policy's text in `deploy/wz-config.toml` still says only the tokio engine reconnects; it is
  generated (`policy_generated.rs`, `Kconfig.policies`), and moves with its generator.
- The measurement of `docs/link-policy-effects.md` is rerun by the integration.

## 7. Tests

- `wz-session-core`: the passes of `RetryPasses` (one face took and another had no room: a
  further pass; no room anywhere: `attempts` pauses then done; nothing had no room: done); the
  dispatcher's gap answers on each channel; a walk under `always` lets a member go on a reliable
  jump and admits it again at its next JOIN, under `off` hands the frame on, a best-effort jump
  is handed on, and each `until-*` acts as `always`.
- `wz-capi-coop`: a retried put on a link with no room answers `Ok(0)` after `attempts`
  pauses with the session open; with room it is heard once and pauses none; on two faces, one
  full, it is heard once on the face with room and offered again on the full one each pass; a
  session whose policy is off refuses it; a chain the lane holds is taken and one longer than it is refused
  by name with nothing sent; a retried delete on a full link spends its passes (run with and
  without `transport-stats`, the owned offer and the lent one); the refusal rule; the asks owed
  when a member let go for a gap arrives again, and not for one that left another way; on a
  group of the test's hand, a reliable jump lets a member go and its JOIN again re-sends the
  write filter's Interest once, seen on what the stack wrote, while a member that closed and
  filters under `write-filter-scope = off` are asked nothing (both forms, the round's by
  `WZ_COOP_VALUE_LOCKS=off`).
- `wz-session-core`: the id a filter asks the groups by (none for a filter that asks nothing or a
  matching listener's own) and its key on the wire by the declaration its row holds.
- `wz-capi-pico`: each door's refusals in their order (the size rule over the options, a zero
  and an out-of-range member, a NULL session or publisher, the policy off), NULL options or an
  all-zero `retry` as the upstream twin, a retry refused in a build without `publish-retry`, a publisher's retried put heard by a peer, and the publisher's policy bit
  kept apart from its encoding.
