# When a session opens its links

Status: reference, 2026-12-11.

A session can open its links in its open, or have the open return before them and its steps open
them. The session policy `link-activation` decides which.

## 1. What upstream does

- **zenoh** opens a session's links in its open: the runtime's start binds the listeners and dials
  the connect endpoints before the open returns (`zenoh/src/api/session.rs` @
  `runtime.start().await?;`, `zenoh/src/net/runtime/orchestrator.rs` @
  `self.connect_peers(&peers, false).await?;`).
- **zenoh-pico** does too, before the read task its options may start
  (`vendor/zenoh-pico/src/api/api.c` @ `ret = _z_open(&zs->_rc, cfg, &zid);`, then
  `if (opts.auto_start_read_task) {`): a session opened without its read task is connected or
  bound and reads nothing until the task starts.

Neither has an open that returns before its links: `at-first-run` and `dials-at-first-run` are
extensions of wz's, and the default of every build and preset is upstream's `at-open`.

## 2. The feature

| | Meaning | wz mechanism | A caller's part | How a gain is measured |
|---|---|---|---|---|
| link-activation | A program whose open returns at once goes on while its session connects; one that registers its tasks before it knows it will run them dials no peer, binds no port and joins no group for a task it withdraws. What it declared meanwhile goes out as each link comes up. | `link-activation` = `at-open` (upstream, the default) or `at-first-run`. The pico ABI's open makes such a session with its links held back (`Prepared::hold_links_to_first_step`), and the first step made of it begins them in the reader's seat (`direct::Session::open_first`), by the one first turn every opening is (`begin_links`). | A program states `at-first-run` where its reference returns from its open before the connection. | Not a gain claim: the two values are two promises of the open, each compared with an open of the same promise. What the session holds after each step is pinned by the tests. |

## 3. The open and the steps

Under `at-first-run`, whoever drives the session:

1. the open reads the config, makes the session and its tables, and returns `Z_OK` with no port
   bound, no group joined and no endpoint dialled, or refuses what it can judge without a link; what
   the program declares meanwhile is held by the session's tables, as for a session declared into
   before its links (`zext_open`);
2. the first step binds the ports, joins the groups and begins the first dial, waiting for no
   answer, and the steps after it complete the handshake as they complete a dial begun again after
   a loss; the links' first replays carry what was declared. A step is a read of the library's read
   task or of a task the program runs, `zext_session_step`, `zp_read` and `zp_spin_once`, and, for
   the first alone, `zp_send_keep_alive` and `zp_send_join`; a put, a declaration and a get are none;
3. links that do not come up close the session: the step that finds it, as each after it, answers
   the code `z_open` would have answered, as does `zext_session_task_run`, and
   `zext_session_get_state` answers it too (`open_failure`, with `session-state`);
   `zp_spin_once`, which answers no code, answers `false`. The start of the library's task does not wait for
   them. The session reads `ZEXT_SESSION_STARTING` until what an open waits for came;
4. a session never stepped, or a task withdrawn before it runs (`zext_session_task_cancel`), has no
   link, and its close has none to end;
5. the time the config gives its connection counts from the first step, so a program that steps late
   is not refused for the time it did not run.

Under `dials-at-first-run` the open makes the first part of that turn, the ports and the groups, and
refuses one it requires as `at-open` does; the first step makes the second, the dial
(`OpenUntil::PortsStand`, `OpenTurn`). A session that dials nothing is open at its open. A write is
taken from the open on where the session listens, as zenoh-pico's peer takes one with no peer yet, and
refused until its link is up where it only dials.

Where the open does not wait for its links, under these values or because the application drives the
session, a config of zenoh-pico's API that states neither connect key dials without end, a client as a
peer: the one dial of a client's default is there for an open that
could then fail, and a client started before the node it dials would end at it. A stated time is that
time, and a node stated required (`exit_on_failure`) is dialled once where no time is.

A port told to be tried again until its time is over (`listen/timeout_ms`) is tried again inside the
first step, as an open tries it. A session `zext_open` leaves prepared hands its links on to its first
step at its start. What each call answers before the session is open and after it failed is the table
of `docs/size/steps/open-engine-driven.md`, section 5.

## 4. Costs

No byte, table, row or allocation: the byte that says what a session's links wait for
(`links_held`) holds the opening too. A build whose domain leaves `at-first-run` and
`dials-at-first-run` out holds none of the steps' opening.

## 5. Tests

- `wz-capi-pico` `files::session_task_door::link_activation` (features `object-pool`,
  `session-step`, `config-drive`, `config-policy`; the ones that read why an opening failed also
  `session-state` and `unstable-api`): a task withdrawn before its first run leaves the session with
  no link (control `at-open`); the first run opens the links and carries a subscriber declared before
  it; the library's task opens them, whether the open or the program starts it; links that do not
  come up close the session and say why (control `at-open`).
- `wz-capi-coop` `tests::returning_open`: a session never stepped sends nothing; its first step
  begins its links and no other call does; the time of the connection counts from the first step; what
  each call answers before the session is open; what a failed opening leaves.
