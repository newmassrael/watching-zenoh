# step-at-rest: a step of the pico C library with nothing handed in

Kind: structural replacement `step-at-rest`, steps 1 to 3. Lane: `one-drive-1220`.
Register rows: `deploy/size-steps/register/rest-1.toml` to `rest-3.toml`.

A program that drives its sessions (`zext_session_step`, timeout 0) steps each of them at every
pass of its loop, whether anything came in or not. In the two-session cost harness a put costs
two passes, and in the first of them the receiving session has nothing yet: its step is empty.
zenoh-pico's read of a link with nothing on it returns at once. This note reads what wz's empty
step does, names each cause, and the steps that take the step down to one look at its links'
marks: no take of the session's lock, no walk of the rows, no turn of the session.

The unit is the instruction count Cachegrind reads (Ir per step and per operation), as in
`docs/design/pass-cost.md`; bytes are measured per step and recorded in its row.

## 1. The reading

The cost harness of the comparison lane (deterministic simulator, Callgrind, both arms in the
form whose program steps its sessions), put/8, one message, the receiving session:

| core | wz empty step Ir | zenoh-pico empty pass Ir | ratio | locks taken in it |
|---|---:|---:|---:|---|
| `38a6bd7111` | 1,618 | 977 | 1.66 | 3: `Session::live`, `wait_rows`, `Found::pending` |
| `c961f33eae` | 1,505 | 981 | 1.53 | 2: `Session::live`, `wait_ready` |

The sending session steps twice per put as well; on `c961f33eae` it takes 24 locks per put, two
of them the port's ask (`asked_when_ready`) and two its accept, at steps that accept nothing.

## 2. Where the step goes

`Session::step_reported` (engine.rs) runs `step_at`, then `read_within`, `read_direct`,
`read_seated` and `pump` (direct.rs), whose `pump_wait` gathers the wait in `seat_wait` and
ends the pass at once when it is idle: quiet, waited, and nothing found. Otherwise the pass walks
the rows (`turn_rows`, `row_turn`) and ends with the session's turn (`end_pass`,
`session_turn`, `serve_session`, `accept_links`).

`seat_wait` reads the faces' entries off their rows with nothing held (`face_entries`), and
puts the session's own entries (its wake, its ports, a dial's answer) under the session's lock
(`Session::live`, `own_waits`) unless the last wait kept them (`kept_ms`). The wait over the
entries is then one look (`wait_rows`, `AppWaits::wait_ready`, `Found::pending`), which reads
the links' marks with no lock where the session lent the transport its rows (`ReadyAt`), and
asks the transport's table under its lock otherwise.

Three causes keep the empty step off that idle exit or put a lock in it:

1. A listener's port on a transport bound to the drive thread was asked at every step
   (`Port::asked_when_ready` false there): `own.asks` set the pass to end with the session's
   turn, which asked the port (`accept_links`) and found nothing, and kept the session's entries
   from being kept. The program's accept raises the port's mark, which the look reads as it reads
   a link's input, so the port needs no ask at a step whose look did not find it.
2. A face with no link was read as one whose dial may be under way (`dials` in
   `face_entries`), so the session's entries, where a dial's answer is put, were put anew under
   the session's lock at every wait. A listener's dial role, which dials nothing, is such a face
   for the session's life. A face at rest holds no dial: the look that leaves it reads a dial
   under way or a link made as no rest (`Session::look`), so a face at rest names no answer.
3. A session that took no rows of the transport (every pico form: `tables-on-use` lays out no
   program queues) has no mark word, so every look takes the table's lock to ask each entry.

The tests of the engine opened the program's links without `waited_by_owner`, a form no product
opens (the pico, C and Rust libraries all wait for their links' input as the links' owner): each
link then reads as one in its own loop, every wait is bounded at a look and no step is idle. The
tests of this replacement open their links as the products do.

## 3. zenoh-pico's read

`vendor/zenoh-pico/src/transport/unicast/read.c` @
`z_result_t _zp_unicast_read(_z_transport_unicast_t *ztu, bool single_read)`: with no single read
it resets the buffer, reads the link (`_z_unicast_client_read`) and returns
`_Z_NO_DATA_PROCESSED` at once where nothing came. Nothing of the session is walked and its lock is not
taken. The 977 Ir of its empty pass are the harness's pass and that read.

## 4. The steps

### 4.1 rest-1: a bound port asked only when a look finds it

`AppListener::asked_when_ready` answers true on any transport: its accept is asked only once a
wait found its mark. Deletes `Port::asked_when_ready`, and with it the session's turn and the
port's ask (two locks of the transport's) at every step of a listening session. Target: the
sending session's two steps per put take no session turn; put/8 down by the turn and the ask, an
estimated 1,000 to 1,500 Ir. Branch `tx-put-1221`.

### 4.2 rest-2: a face at rest names no dial's answer

`face_entries` sets `dials` only for a face with no entry that does not rest, so a session whose
faces have links or rest keeps its own entries from one wait to the next and its empty step takes
no lock of the session. Deletes the take of the session's lock in `seat_wait` at every empty step
of a session with a dial role at rest (`Session::live`, `CoreGuard::drop`). Target: an empty step
of either session takes no lock of the session, walks no row and turns nothing
(`tests::app_listen::under_way::at_rest`). Branch `rest2-1221`.

### 4.3 rest-3: the links' marks read with no lock in every form

A session that lent the transport no rows has its links in rows of the table's own, which carry
no mark word, so its look asks the table under its lock (`Found::pending`, `AppWaits::ready`).
The table keeps one mark word for the rows of its own as it keeps one for each lent run, and the
waits read it as they read a run's. Deletes the table's lock in a look that finds nothing, in
every form. Target: an empty step of the receiving session takes no lock at all, at or below
zenoh-pico's 981 Ir. Not started; its design is read against the table's rows before any code
(`crates/wz-session-core/src/app_link_table.rs`, `ready_word`, `ReadyWord`).

## 5. Bytes and RAM

Steps 1 and 2 delete code and add none. Step 3 adds one word to the table for the rows of its own
and deletes the asks of a look; its bytes are measured with it.

## 6. Order and the other lanes

Step 2 is built on step 1. Both touch `pass-cost`'s PC-2 (one hold of the session per pass) and
`one-drive`'s step 2f (the session's entries kept in the read's rows): they take holds and asks
out of the empty step, which PC-2 then does not count, and they make 2f's keeping reach a listener.
