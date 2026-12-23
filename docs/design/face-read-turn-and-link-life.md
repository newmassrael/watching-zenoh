# One read turn for a face, its link's life one machine

Status: in progress, 2026-12-17.

Lane `l3-readturn-1215`. Fact F8 of `l3-session-owners.md` section 2: a face's read and its link's
life, api 5,828 (L3) / 23,964 (engine) against the reference's read-turn 0 / 3 and peers 2,633 /
2,924. This note attributes those bytes body by body, states the structure that replaces them and
the steps that build it, each deleting the old path on its branch.

## 1. The reading

Symbol sizes (inlined bodies included) of the api twin `pico-api-coop-nostd` from the size
receipt of tree `42c506f3` (main, 2026-12-15), and of the client `pico-client-coop-nostd` from the
receipt of this lane's base tree `3ce420a1`. A symbol's size counts every body inlined into it, so
the rows below overlap the line-owned figures of the L3 note and do not sum to them.

| body | api | client | what it holds |
|---|---:|---:|---|
| `Session::look` (engine) | 7,987 | 1,258 | the face's look under the session's lock, and in the api the group's row's look (`group_first`, `group_locked`, `group_input`, `group_after`, `group_last`) |
| `SessionState::look` (L3) | 4,887 | 1,669 | the life's carry loop with the engine's link I/O inlined (`DirectIo`: dial, handshake, bring-up, loss, let-go) |
| `Session::session_turn` | 5,105 | - | the session's own entry: its bookkeeping, the accept, the calls it leaves, the periodic jobs |
| `Session::pump` | 4,544 | 324 | the wait (`pump_wait`: the kept set's pass or a gathered wait) and the turn of the rows (`turn_rows`: the kept pass's loop, `walk_rows`, `end_pass`) |
| `Session::link_wait` | 2,925 | 941 | the wait gathered under the session's lock over every face, port and due |
| `Session::place_link_session` | 2,785 | 2,034 | a made link's session built in its face's place |
| `Session::walk` | 1,279 | - | a step of a face's pump with nothing of the session held |
| `Session::row_turn` | 780 | 964 | a face's turn: look, step, look |
| `UnicastLink::input` | 1,643 | 1,299 | the life's one machine (SCE `unicast-link`) |

## 2. Where the bytes come from

- **The same work written again for each caller.** A face's pump is stepped by five bodies: the
  whole turn (`row_turn`: look, step, look again where the step made the life due), the quiet turn
  (`row_turn` with a pass: `step_owed`, then the step), the kept pass's loop in `turn_rows`, and,
  where reads lead each other, `step_kept` and the kept branch of `step_lent`; the read team's
  `own_pass` claims and steps by `step_lent` again. The wait is gathered by two bodies (the kept
  set's `pass_on_kept` and `link_wait`), and a pass ends by three (`end_pass`, `end_wait`,
  `serve_stepped`).
- **The look after a step stays.** A whole turn looks before its step and again after it where the
  step made the life due (`Session::walk` arms the life at once when it ends the pump or moves the
  link's session). Left to the next pass, that edge would wait for the program's next read where
  the program reads once at a time (`zp_read`), so a read that found its link lost would not
  report it: the second look is the read's own, and is kept.
- **The life machine is not duplicated.** It is one SCE machine for every row; the carry loop is
  one body, `SessionState::look`, generic over the engine's I/O (`FaceIo`). Its 4.9 K in the api
  are the I/O of the life's duties, not a second machine.
- **The group's row inside the face's look** is ~5.3 K of the api's 7,987 (the look was 2,695 B
  before `group_look` 6,166 was folded into it, which saved ~0.9 K). A group is a row of the same
  table, and its form is read once per row.
- **The session's own work inside the read's bodies**: `session_turn` inlines the accept, the
  periodic jobs and the calls the bookkeeping leaves; the look's carry (`carry_look`) inlines the
  replay turn, the faces' tell and the gets' end. Each is out of line where it is large; what stays
  inline is its gate.
- **The generality of the forms** costs nothing in one image: each image compiles one lock form
  and one reader form (`cfg`).

## 3. The reference's structure

`vendor/zenoh-pico` 1.10.2: one executor spins its tasks by wake time (`src/runtime/executor.c`).
The unicast read task (`src/transport/unicast/read.c`, `_zp_unicast_read_task_fn`) reads one
batch of a client's link, or waits on every peer's socket and reads each pending one, and decodes
and dispatches each message (`_z_unicast_process_messages`). The lease task
(`src/transport/unicast/lease.c`, `_zp_unicast_lease_task_fn`) drops a peer that sent nothing in a
lease, and the keep-alive task sends one where nothing was sent. A link's open and its handshake
are made before any of them runs; a lost client link is reopened by a task of the session's. So a
peer is read by one body, and its life moves at the edges its read or its lease finds.

## 4. The structure

- **A face's turn is one body**, `Session::row_turn`, called by every reader: the read's walk of
  the rows, the kept set's pass, a leading read's step and the read team's owner. It looks at the
  face's life where the life's edge came (its time, its link's end, the open's wait for the dial
  role, a whole turn), steps the pump where a step is owed, and looks again where the step moved
  the life. No reader steps a face by a body of its own.
- **The life is one machine**: SCE's `unicast-link`, told by `SessionState::look`'s carry loop,
  its I/O the one type parameter `FaceIo`. The row's form (a link's face or a group) is read once
  per row; it is not made a type parameter of the turn, since each monomorph would carry the turn's
  skeleton again (the folding of `group_look` measured that skeleton at ~0.9 K).
- **One wait body** over one registered set: the kept set becomes the set every pass waits on,
  updated at the edges that change it (a face placed or gone, a port opened or held), so no pass
  gathers its wait under the session's lock again.
- **The session's own work leaves the turn**: what a look or the session's entry leaves to carry
  out is noted in one owed-work word and carried by one body at the pass's end.

## 5. Steps

| step | builds | deletes | accepted when (coordinator's reading on the tip) |
|---|---|---|---|
| F8-1 | one turn body: the kept pass, `step_kept` and `step_lent`'s kept branch turn each face by `row_turn` | the kept pass's own steps in `turn_rows`, `step_kept`'s and `step_lent`'s copies of the step and of its reading of the life | the four images at or below the base; the api's `pump` -150 B or more |
| F8-2 | one owed-work body for what a look and the session's entry leave | `carry_look`'s calls and `make_seat_calls` as two bodies | set on F8-1's tip |
| F8-3 | one wait body over the registered set | `pass_on_kept` beside `link_wait`, the gather under the lock on every pass | set on F8-2's tip; touches the Windows posted completions and the reader-never-waits contract, whose tests are its regression bar |

The F8 target for the api, once F8-3 lands: engine F8 bodies 23,964 to 18,000 or less. The client:
5,128 to 4,300 or less. Each step's figure is fixed again on the tip the step before leaves.

## 6. Tests each step keeps or changes

- F8-1: every behaviour test unchanged, and each turn counted once (`face_turns` or
  `quiet_steps`) as before. New: a pass on the kept set whose step ends a face's pump looks at that
  face's life in the same pass, through the one turn, so its read reports the end.
- F8-3: `owed.rs` and `room_wait.rs`'s reader-never-waits tests and the posix runtime's Windows
  completion tests unchanged.
