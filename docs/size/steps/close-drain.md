# A link's close by one path, and the read turn's wait (rem-P7)

Status: design, 2026-12-10. Step **rem-P7** of the register (`deploy/size_register.toml`,
"one read turn", `docs/design/sessions-remainder.md` 4b) is taken by this lane; its first step,
**close-D1**, is built on `99a352ecbd` and measured (section 3). Families `peers` and `open-close` (the close),
`read-turn` (the wait).

## 1. The reading

`size_ledger_gate.py --explain --lines` of pico-client-coop-nostd at `ff844ae29d`, by the lines
each body's owner is read from:

| body | B | of it |
|---|---:|---|
| `link_wait` (the read's wait, `engine/direct.rs`) | 1,616 | `LinkSupervisor::idle_wait` (`faces.rs`) 559, the session's dues and bounds (`engine.rs`) the rest |
| `end_links` (the session's end, `engine.rs`) | 1,492 | `LinkSupervisor::drain_closes` 334, the two walks of `end_faces` 263 |

The client's table holds the dial role's face alone (`FACE_PLACES` is one where the build fixes
its shape, so `FacePlaces::TAKES` is false).

## 2. What was proposed, read against the code

The close's drain read as the read turn's wait: a link told it ends gathered by `idle_wait` as a
wait for room, its close's due bounding the wait as a dial's wake does. Not taken:

- **The wait it would gather in is the reader's.** `idle_wait` gathers into the reader's buffer
  (`WaitRoom`), which the reader holds; the end runs under the session's lock and holds no seat,
  and its drain gathers into a buffer of its own frame (`OwingWaits`), so the close allocates
  nothing and waits for no reader.
- **A closing link is asked otherwise.** The read asks a link what it holds (`FaceWire::look`)
  and waits for its input; the drain turns the link's close (`FaceWire::close_turn`, a write) and
  waits for its room alone, since input on a link no one reads any more ends every wait at once.
  The read's wait would carry a branch for the close at every face of every read.
- **The bounds differ where nothing is waited on.** Where no link names a wait, the drain sleeps
  to its first due; the read answers no wait at all unless a dial or a port bounds it.

What the read and the drain share is the wait itself (`LinkWaits::wait`), which is one body already.

## 3. close-D1: a table of one face closes its link by the link's own end (built)

A link's close has two paths. Its own end (`FaceSession::end`, the session's `end_link`) tells
the peer and drains the close on the link's stream (`StreamFlow::close_blocking` and the
datagram flow's), a loop of the link's close turns and its stream's wait for room. The end of
the faces (`LinkSupervisor::end_faces`) tells every link apart (`FaceWire::tell_close`) and
drains them side by side (`drain_closes`), so the end waits for its slowest link and not for the
sum of them; then it ends each link (`FaceWire::close`), which finds the close drained.

Side by side is a fact of several links. A table of one face has none beside its own, and there
the two paths are the same behaviour: tell, then drain one link to its due. So `end_faces` tells
apart and drains side by side only where the table takes faces (`FacePlaces::TAKES`), a constant
of the table's type; a table of one face ends its link by the link's own end, which it called
already. The drain, its gather and its wait leave such an image whole. A link whose place another
thread holds is closed by that holder as it lets go (`SiteWire::close`, `close_or_next`), as the
drain left such a link before.

Test: `faces::tests::a_table_of_one_face_ends_its_link_by_the_links_own_end`: in a table of one
place the link is told nothing apart, takes no turn of a drain and no wait, and is ended once;
the CONTROL is the same link in a table that takes faces, told and drained side by side. The
drain's own tests run on tables that take faces and stand unchanged.

Estimate -250 to -450 B in pico-client-coop-nostd (`drain_closes` 334, the tell's walk, the
drain's clock and waits handed from `end_links`); nothing in a build whose table takes faces.

Measured (`size_ledger_gate.py` of the step's image against the same tree without it):
pico-client-coop-nostd -909 B (driver -588, sessions -32, the rest of the drain's wait and clock
out of the other areas); its on-use form, pico-peer-coop and pico-api-coop-nostd 0, their tables
taking faces. The engine's close over a table of one face is the default form of `wz-capi-coop`
(no `listen`, no `group`), whose close tests run it.

Overlap: `e2d-T2-4` (owner `e2`, `faces.rs`) is not started; this step edits `end_faces` alone
(its two tests of `P::TAKES`), which T2-4's supervisor state does not name.

## 4. What stays of rem-P7

The read turn's own bytes (`session_turn`, `pump`, `link_wait`'s dues) are read by line after
close-D1 is measured, against `sessions-remainder.md` 4b's table, and their steps written here.
