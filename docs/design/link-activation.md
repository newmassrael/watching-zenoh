# When a session opens its links

Status: reference, 2026-12-11.

A session whose read task does not start with its open (`auto_start_read_task` false, the task
then started by `zp_start_read_task` or run on a thread the program makes,
`zext_session_task_arm` and `zext_session_task_run`) can open its links in the open or at the
task's first run. The session policy `link-activation` decides which.

## 1. What upstream does

- **zenoh** opens a session's links in its open: the runtime's start binds the listeners and dials
  the connect endpoints before the open returns (`zenoh/src/api/session.rs` @
  `runtime.start().await?;`, `zenoh/src/net/runtime/orchestrator.rs` @
  `self.connect_peers(&peers, false).await?;`).
- **zenoh-pico** does too, before the read task its options may start
  (`vendor/zenoh-pico/src/api/api.c` @ `ret = _z_open(&zs->_rc, cfg, &zid);`, then
  `if (opts.auto_start_read_task) {`): a session opened without its read task is connected or
  bound and reads nothing until the task starts.

Neither has a value that waits for the task: `at-first-run` is an extension of wz's, and the
default of every build and preset is upstream's `at-open`.

## 2. The feature

| | Meaning | wz mechanism | A caller's part | How a gain is measured |
|---|---|---|---|---|
| link-activation | A program that registers its tasks before it knows it will run them dials no peer, binds no port and joins no group for a task it withdraws; one it runs connects on the task's thread, with what it declared meanwhile. | `link-activation` = `at-open` (upstream, the default) or `at-first-run`. The pico ABI's open makes such a session with its links held back (`Session::hold_links_to_first_run`); the program's first run of its armed task opens them on its thread before it reads (`Session::run_program_reader`), and `zp_start_read_task` opens them before it starts the library's task (`CoopDrive::open_held_links`). | A program states `at-first-run` where its reference activates links in the task. | Not a gain claim: the two values are two contracts of the open. What the session holds after each step is pinned by the tests. |

## 3. The open and the first run

Under `at-first-run`, for a session the library drives whose read task the open does not start:

1. the open reads the config, makes the session and its tables, and returns `Z_OK` with no port
   bound, no group joined and no endpoint dialled; what the program declares meanwhile is held by
   the session's tables, as for a session declared into before its links (`zext_open`);
2. the first run opens the links as the open would have, as far as the link is up, on the thread
   that runs the task, and the run then reads the session; the links' first replays carry what was
   declared;
3. a refusal there closes the session: `zp_start_read_task` answers the code the open would have
   answered, and `zext_session_task_run` answers `Z_ERR_SESSION_CLOSED`;
4. a task withdrawn before it runs (`zext_session_task_cancel`) leaves the session with no link,
   and its close has none to end.

A session whose read task starts with its open, one the application drives (it runs no task) and
a build without `multi-thread` (whose session reads from its open) open their links at the open
under either value. The start of the library's task opens nothing while a task of the program's is
armed: that task's run does.

## 4. Costs

One flag in the engine's state (`links_held`), in a build with threads; no table, row or
allocation.

## 5. Tests

- `wz-capi-pico` `files::session_task_door::link_activation` (features `object-pool`,
  `session-step`, `config-drive`, `config-policy`; the last test also `unstable-api`): a task
  withdrawn before its first run leaves the session with no link (control `at-open`); the first run
  opens the links and carries a subscriber declared before it; the start of the library's task
  opens them; links that do not come up at the first run close the session, the start answering
  what the open answers (control `at-open`).
