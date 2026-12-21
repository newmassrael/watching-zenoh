# A multicast group as one face of the transport

Status: in progress, 2026-12-15.

Fact F6 of the session plan. Lane `l3-group-1215`, fact F6 of `docs/design/l3-sessions-1215.md` section 2: a group's members and
its step. Coordinator ruling of 2026-12-15: the area is judged by its job, wz's `multicast` job
against zenoh-pico's (`jobs` of `deploy/size_ledger.json`, the same owner rows on both sides).

## 1. The reading and the target

| case | wz `multicast` job | zenoh-pico `multicast` job | ratio |
|---|---:|---:|---:|
| pico-api-coop-nostd, at `a73668e755` | 30,170 | 10,626 | 2.84 |

Target: 30,170 B to at most 10,626 B. zenoh-pico's job is its multicast transport
(`src/transport/multicast`), its multicast link and its UDP multicast port; its session layer holds
nothing of a group. Within wz's job the group's own bodies came to about 22 KB on that build
(`group_step` 4,344, `StepReads::take` 5,197, `settle_groups` 2,850, `join_group` 2,121,
`answer_owed` 1,529, `tell_group` 1,438, `build_answered_join` 1,286, `note_member` 1,185,
`retract_member` 1,120, `GroupRow::place` 919); that sum attributes work inside the job and is not
the verdict.

## 2. The structure

- A group is one face of the one transport (L2): its socket, its read, its send and its due.
- Its members are one table of that face, the group's member table (session-core's
  `MulticastDispatcher` in the group's row), as zenoh-pico keeps one list of peers for each
  multicast transport. Every reader of the members walks that table: the walk of the members by
  key, the router's routers, the faces that stand, a history of the faces and what the watchers of
  the faces are told.
- The session layer does not know the group. What the session's watchers of its faces are owed of
  a member is kept in the member's row (its told column, `face_plane::MemberChanges`), which holds
  the row from the member's arrival until its departure is told.
- When the faces fold into one table of rows (`docs/design/l3-one-session-body.md`, S1), the group
  is a row kind of that table and its member table stays the group row's own table; the group
  row's due is the least of its members' leases, which the group's step computes.

## 3. The steps

Each step writes the new body and deletes the old path in the same branch.

| step | one | deletes |
|---|---|---|
| G1 | member table | the face table's peer rows (`PeerRows`, `PeerRow`, `FacePeerRows`, `NoPeers`), their arena part and the engine's `note_member`; the told column moves into the member's row |
| G2 | departure | `retract_member` and the member scope's own rows (`multicast_member_scope`): a member leaves through its row alone |
| G3 | step | the step's second read of the members (`StepReads::take` beside `group_step`) |
| G4 | open | the join's separate build (`join_group`, `build_answered_join`, `GroupRow::place`) |

The group's share of the declarations' writer (`settle_groups`, `answer_owed`, `tell_group`) folds
into the one writer of L3-2 (`write_owed`), in that lane.
