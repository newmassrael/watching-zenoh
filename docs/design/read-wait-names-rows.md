# The read's wait names its rows: no set of owned faces beside it

The read task's wait is made from the faces' entries; what it finds ready is a list of those
entries. Today wz keeps, beside the wait, a list of the faces each entry belongs to (`KeptWaits`):
a whole pass writes it as it steps each face with no look, a mark says the wait still names every
face on that list, and a pass on the kept wait maps each found entry back to its face through it.
L4 (a) of `read-life-by-events.md` gave a port's entry the row it belongs to. This note gives each
face's entry its row in the same way. The list, its marks and its checks are then what the entries
already say, and they are deleted.

## 1. The reading (api image, `pico-api-coop-nostd`, frames of the size ledger)

| wz body | bytes | what it does | zenoh-pico | bytes |
|---|---:|---|---|---:|
| `Session::pass_on_kept` | 874 | wait on the kept set, check the owned faces, map what it found to faces | `_zp_unicast_read_task_fn`'s peer branch, `_z_unicast_wait_peer_event` | inside 1,210 |
| `KeptWaits::keep` / `settle` / `names` (in `turn_rows`) | 391 | at a pass's end, check that the wait names every owned face | none | 0 |
| `KeptWaits::found_unowned` / `owned_alone` (in `end_pass`) | 165 | whether a found entry is a port's or the wake's | none | 0 |
| `KeptWaits::own` (in `walk_rows`) | 79 | write the face of each step with no look | none | 0 |
| `ReadyRun` of `WaitOn` and its `contains` in the walk | about 60 | whether a face's entry was found | `_z_unicast_wait_iter_set_ready` (`peer->_pending = ready`), `if (curr_peer->_pending)` | 11 |

The zenoh-pico lines, at the pinned version:
`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_unicast_wait_iter_set_ready` writes the
readiness on the peer itself. The same file @ `if (curr_peer->_pending)` reads it by the walk of
the peers. Nothing keeps a list of peers apart from the wait, so nothing checks one.

## 2. The contract

- Each face's wait entry carries its row, as a port's does (`LinkWait::port`, `port_row`), in
  the padding the entry already has: no RAM grows.
- What a wait found is read as rows: a found entry with a face row is that face's, one with a port
  row is asked as L4 (a) asks it, one with no row is the session's wake.
- A wait is waited on again only while no row moved (`PumpRows::moves`) and the pass turned no
  face whole: one flag beside the wait, not a list.

## 3. The steps

| step | what it does | deletes | test that turns red without it |
|---|---|---|---|
| K1 | a face's entry names its row, and the wait says as it is gathered whether it names every face and asks for room on none (`IdleWait::steady`) | the `(WaitOn, row)` list (`Owns`, `KeptWaits::own`, `owns`, `owns_turned`, `OnKept::owns`), `names`, `owned_alone`, `Mark` and its writes, `OnKept::serve`'s search of the list | a face's entry names its row and no other entry names it; a wait over a face that owes, or past its room, is not steady; a whole pass keeps a steady wait and hands back one that is not |
| K2 | the pass steps the rows its wait found, read off the found entries into a set of rows, a bit a row (`FaceSlots`, the body the dropped publish's set is); a face's tag is as wide as a `u16`, so every face's entry names its row (held by a const assert) | `ReadyRun` of `WaitOn`, `QUIET_RUN` and its overflow, and the `contains` searches in the walk and in `kept_face` | a found face entry steps its row alone, and a face not found is not stepped |
| K3 | decided after K2 is measured: the wait gathered with no lock from the rows' entries, as zenoh-pico walks its peers for each wait, so no wait is kept between passes | the kept wait itself and `pass_on_kept` | named when the step is designed |

## 4. The estimate

K1 and K2: -600 to -1,100 B on the api image (the bodies of section 1, less the row tag's reads).
K3 is not estimated before K2's measurement: the gather under the lock (`link_wait`,
`LinkSupervisor::idle_wait` 1,590 B) also gathers the ports, the dials and the groups, which are
the session's state.

## 5. What this note does not claim

It does not change when a face is looked at or stepped, nor the order of the walk. It claims no
figure before each step is measured on the register's row
(`deploy/size-steps/register/l3-K1.toml`).
