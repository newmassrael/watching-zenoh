# The querier's get by stage, and the router's heap peak by site

Status: in progress, 2026-12-22.

The design of two cells of the closure table (`docs/size/readings/closure.md`): instructions per
get of the querier, read by stage against zenoh-pico (section 2: the instrumentation, the stages
`scripts/host-bench/op_stages.tsv` defines, the reads and the steps), and the router's heap peak,
read by site (section 3: the read, H0, and the structure that brings it down; no run has read wz's
router heap by site yet). Section 6 reads the read task's turn and the open by structure. The
first read with the rules of step G0 (`916c720d8f`, run `host-20261128T034036`) put the get at
13,428.9 against 12,478.1 (1.08).

## 1. The two cells

| cell | reading | source | what this note adds |
|---|---|---|---|
| instructions per get, the querier | 13,428.9 against 12,478.1, **1.08** (the op role's line; G0 on `916c720d8f`, 2026-11-28); the closure table's 1.61 is `cf6ca0963`'s | `win-budget/ir-send-query.md` 1; this note 2.3 | the stage instrumentation (2.1), the stages (2.2), the read on three trees (2.3), the steps (2.5) |
| `router/heap/r1/1024/heap_peak_kib` | ceiling **3.52** (2026-11-22, stale) | `deploy/ap_superiority.json` | the read by allocation site (3.2), the structure (3.3), the steps (3.4) |

**The querier's 1.61 is stale twice.** A later opprofile run, on tree `b950b95bef` (an ancestor of
main, 2026-11-26 `host-20261126T062354`, the window harness), reads the querier's get at 11,233.6
against 12,060.0 net, **0.93**, and the queryable peer at 0.94 net; no document records that run.
Main has moved more than 1,700 commits past `b950b95bef` since (the get held as a row of the session's tables
among them), so neither figure is main's: step G0 re-read it, at 1.08 (2.3).

## 2. The querier's get

### 2.1 The instrumentation

`scripts/host-bench/op_stages.py read` reads the two callgrind files opprofile already writes for each
arm (`get-<arm>-200.callgrind`, `get-<arm>-1200.callgrind`) and their `.op` counts, and cuts the
op role's line into stages:

- every instruction callgrind counted is the exclusive cost of one function, so a run's exclusive costs
  add up to its total exactly (the reader refuses a file whose costs do not add up to its summary);
- a row of `op_stages.tsv` names a function's stage (op, arm, stage, shell pattern; the first row that
  matches wins); a shared body (`memcpy`, `malloc`, a lock, a PLT stub, a generic helper of either
  library) is `@caller`: its cost goes to its callers in proportion to what each call of it cost, read
  from the same file's call arcs, and on up while the caller is `@caller` too;
- a stage's figure is its sum in the larger run less the smaller, over the gets the larger did past the
  smaller, as the line is; so the stages of an arm add up to its line, and a function no row names is
  the stage `unclassified`, listed by name. Over 2 percent of the line unclassified, the read says
  NOT-READ and exits 1 (the rows to add are the names it lists).

`opprofile` calls it for every operation that has rows (`opprofile_stages`), writes
`stages-<op>.tsv` beside `per-op.tsv` and the table into `report.txt`. A stage is a reading aid,
not the verdict (`ir-send-query.md` D5): a refused or partial read changes no exit status. The
selftest (`op_stages.py --selftest`, a Layer C0 leg) holds the reader, the hand-up of shared costs,
the rules and the committed table.

**Rejected: callgrind toggles per stage** (`--collect-atstart=no --toggle-collect=<stage entry>`, one
run pair per stage). The library is built with fat LTO, and callgrind keeps the code of one
symbol that came from several source files as several function nodes of one name, with a call between
them. A toggle on that name turns collection off and on again inside the stage, and the nodes'
inclusive costs overlap: on `b950b95bef` the four nodes named `wz_capi_pico::get::issue_get` have
inclusive costs of 3,414, 1,953, 969.6 and 208.8 instructions per get (6,545) under a `z_get` of
3,860. Exclusive costs are additive whatever the nodes are, need no run of their own, and every
opprofile run already holds them. **Rejected: inclusive costs of a stage's entry function** from
`callgrind_annotate --inclusive=yes`, for the same overlap, and because a body two stages call
(the frame writer, the clock) would be counted in both.

### 2.1a The get's answer as one event

**Two runs of one tree read 1.08 and 1.20** (G0 and qh2, both on `e243d831c6`'s code: wz 13,429 then
14,231, zenoh-pico 12,478 then 11,885), the difference almost all in wz's wait (1,686, 2,136) and executor
(1,012, 1,236). The cause is in the input, not the code: each library's queryable sends a get's Response
and its ResponseFinal in two sends, and whether the querier's read task finds the second in the socket
when it reads the first is how the host scheduled the two processes. On G0's run wz read 1.068 times a
get and zenoh-pico 1.679 times (`recv` calls of the counted process, the larger run past the smaller over
the gets; both walked 2.000 batches a get), and every extra read is a turn of the read task: its wait, its
look at the link, its clock. A figure that follows the scheduler is not a function of the code.

**The structure: the get's link is a relay** (`scripts/host-bench/get_relay.c`, `pico-compare.sh`
`opprofile_relay`). The querier connects to it and it to the queryable. It reads whole batches of the
stream (each behind its two-byte length) and changes none; a Request the querier sends makes its id
outstanding, and what the queryable sends while an id is outstanding is held until that get's
ResponseFinal is among it (as a batch's first network message, or as its last bytes), then written to the
querier in one send. Each get is one readable event on both arms, released by the protocol's own event,
with no timer. The queryable's sends and its counted window are unchanged.

**Rejected: counting the read task per poll and taking the extra polls off the line.** The turns a get
costs and what each turn costs are two unknowns, and two runs whose turns per get differ only by chance
do not separate them; a line corrected by a modelled turn cost is a model's figure. **Rejected: one
batch per answer at the queryable** (`zp_batch_start` around the reply and the drop of a query taken from
the loan): it moves the queryable's own line, which the same runs measure, and on wz the taken query is
the kept-query path (`z_query_take_from_loaned`, a deep copy and `QueryHolder::keep_query`), not the
answer a callback makes.

**What the run says.** Each get run's relay line (`get_relay requests= finals= releases= held= passed=
overflows= untracked=`), and NOT-MEASURED for an arm whose run released fewer answers in one write than
it saw Requests, saw fewer Requests than gets, or wrote a held run early; and the querier's socket reads
per get (`opprofile_reads`), 1 through the relay on both arms: the turns the line is made of, reported
apart from its instructions.

**Expected.** zenoh-pico's line falls by its 0.68 extra reads a get, each about 925 instructions of wait
and executor on G0's figures (1,554 over 1.679 reads) and a share of its read stage; wz's by its 0.068.
About 11,650 against 13,230 on G0's other figures, 1.13 to 1.15, and the same in every run to the
keep-alives' turn or so a run (under 1 instruction a get).

### 2.1b The run's start as an event

**What failed.** Main ran the relay's get three times in one job; two runs read the same line (zenoh-pico
11,839.6 and 11,845.8, wz 13,345.0 and 13,358.0, socket reads per get 1.000 and 0.997), and the third left
arm W's larger run with no `done=`: `op_probe: ready 802 ms after the start instant`, then exit 1. Its
callgrind file says where the time went: 409,266 instructions in all, the loader's relocations most of them,
`z_open` 50,630 against 48,431 in the same arm's two good runs (one turn of the dial's wait more, one
`connect`, no second dial), and no get. The relay saw the handshake and the queryable's declarations pass
(`passed=5`, as in every good run) and no Request; the queryable answered none. The open did its work and
nothing in the protocol went wrong; the process was ready 3.8 s after the lead ended, where the good runs'
sessions were open 0.6 s after it (`open_lead_ms` 2,389 of the 3 s settle), and it executed almost nothing
in the difference: the host's scheduling of a process under valgrind on busy CPUs, not the library.

**The cause is the structure.** The start instant was fixed before the counted process ran, as a guess of
how long it takes to be ready (`PICO_CMP_OPPROF_LEAD_S` plus `_SETTLE_S`), and a slow host outran the
guess. Two more holes of the same kind: the relay's port was chosen by `bench_port` before it was bound
(checked against `ss`, so another run could take it in between; in the failed run the relay did bind
it and relayed this run's handshake, so there was no collision there), and the querier's count began with
nothing saying that its session knew the queryable yet.

**The structure now** (`op_probe.c` `-a -`, `pico-compare.sh` `opprofile_trial`):

- every counted process gets ready and says so (`op_probe: ready ...`), then reads the start instant from
  its standard input, a FIFO the script holds open both ways (`opprofile_gate`);
- the queryable is ready once its queryable is declared; the relay listens on port 0 and says the port the
  system gave it (`get_relay listening port=`), which the script reads once the line is whole; the querier
  is ready once its session knows the queryable's declaration: it declares a querier on the key, a matching
  listener on it and reads the status once (a queryable that already matched calls no listener), waits for
  a match by the listener with a deadline (`-r`, `PICO_CMP_OPPROF_READY_S`), and undeclares the querier
  before the count, so the counted gets run with no querier, as before. zenoh-pico's querier asks the peer
  for its queryables by an Interest (`_z_write_filter_create`, current and restricted in peer mode), wz's
  reads what the session already holds; both arms' write filter is the one fact;
- the script takes the instant only then: for get the guard plus `PICO_CMP_OPPROF_START_MS` (2000) from
  the querier's readiness, so the queryable's window opens after every process was ready; for the others
  the settle from the operation's readiness;
- the queryable keeps its session until a second line on its input, written once the querier has ended,
  so it outlasts the querier by that event and not by `-d` seconds.

A process that ends or is not ready within its bound ends the attempt; the attempt's report line carries
what each process said last (`opprofile_said`, valgrind's lines skipped), and the trial starts again on
another port. Every exit of `op_probe` prints why: a refusal with the library's code (`z_open`, a
declaration, the querier, its listener and status), the instant missed or not given, a wait that ran out,
and SIGTERM from the script's timeout (an async-signal-safe line naming the phase and the operations
begun). The last line adds `first_error=` when an operation failed and `peers_at_end=`, the peers the
session lists after the span; the queryable's adds `refused=`; the relay's adds `ended=` (querier-closed or
queryable-closed on a run's end, 2.1c).

**Not read to its end.** What a wz querier's `z_get` does when the session knows no queryable for the
key (whether the route asks no face and finals at once): the readiness makes it moot for the count, and
a get that fails now shows as `failed=` with its code.

**Expected.** No change to either library, so no size or receive Ir effect. The op role's line moves by one
instruction a get on both arms (the store of the operations begun, for the SIGTERM line); the readiness
work (the querier, its listener, the Interest) is the same in both runs of an arm and cancels. The three
runs read as runs 1 and 2 did, and a slow start delays a run instead of failing it.

### 2.1c The start on readiness, one mechanism for every window

Main's three runs of 2.1b read the op role well and stable (zenoh-pico 11,829.6, wz 13,363.2 per get,
1.13; the relay's releases equal its requests; `ended=querier-closed` on zenoh-pico, `queryable-closed`
on wz, the side whose close the relay reads first after the querier's Close). Three things were red.

**The queryable's role had no total.** Every peer line was NOT-MEASURED with no `in_window=` in any run.
`op_probe`'s queryable waited for its standard input to END after its window, while the script wrote a
second line and held the FIFO open for writing (`bench_gate` opens it both ways, so that a line written
after its reader ended raises no SIGPIPE); the processes the script starts inherit that descriptor too, so
the end never came, `timeout(1)`'s SIGTERM ended the queryable after the run's whole life bound, and its
handler's line replaced the line that carries `in_window=`. The script and the program disagreed on what
ends the queryable; the line is the one that can hold, so the program now waits for the next line (or the
input's end), and a selftest arm holds the premise: a reader of a held gate sees no end of input.

**The selftest built the examples.** The build dispatch of `pico-compare.sh` named the modes that build
their own arms and the bench modes, and sent every other mode, `selftest` among them, to the upstream
examples' build (`z_ping` and three more), which needs the libraries a measuring mode builds first. Only
`rtt` and `thr` run those examples; they are now named, `run-text` joins the modes that build their own
(`perf_build`), and every other mode builds nothing.

**subprofile fixed its instant in advance.** Its callgrind run took the window's instant when the
subscriber started (the lead plus three seconds), and on the integration run the publisher was not ready
by it (`open_lead_ms` absent, `window_lead_ok` NOT-MEASURED): the hole 2.1b closed for opprofile, in the
other mode. Both modes now run one mechanism:

- `bench_window.h`: `bench_await_start` prints `<program>: ready to start ...` and reads the instant,
  `bench_await_end_line` the receiver's end, `bench_end_line_due` a look between spins for the
  single-threaded loop; standard input is read a byte at a time with `read(2)`, so no stdio buffer holds a
  line where `poll(2)` would not see it. `op_probe`, `count_sub` and `paced_pub` take `-a -` through it;
- `pico-compare.sh`: `bench_gate`, `bench_ready` (the one ready line, so a line of a start missed is not
  readiness), `bench_launch_ready` (CMD on its gate, awaited until ready, why it was not), `bench_stop`,
  `bench_settled` and `bench_said`. `opprofile_trial` and `subprofile_window_trial` are each a run of them;
- `subprofile_window_trial`: count_sub under callgrind is ready once its subscriber is declared, paced_pub
  once its publisher is; the instant is the guard plus `PICO_CMP_SUBPROF_START_MS` (2000) from then, written
  to both; the subscriber keeps its session until a second line, written once the publisher has ended; an
  attempt that fails is a line of the report and starts again on another port, up to
  `PICO_CMP_SUBPROF_TRIES` (3), each readiness bounded by `PICO_CMP_SUBPROF_READY_S` (60).
  `PICO_CMP_SUBPROF_WAIT_S` and the guard's bound under the old two-second lead are gone. The tools that
  count the whole process (strace, perf) share no instant and keep their two-second lead.

**Not done here.** The two waits left are 2.1d.

**Expected.** No change to either library: no size or receive Ir effect. The queryable's role is read
again (the line of 2.1a), the op role's lines as before; subprofile's callgrind lines as before, a slow
start delaying a run instead of failing it; `selftest` builds nothing and passes on a tree with no build.

### 2.1d The subscriber's match, not a lead or a sleep

The two waits 2.1c left were guesses of the same kind: opprofile gave count_sub, the peer of every
operation but get, `PICO_CMP_OPPROF_LEAD_S` (8) to listen and the operation `PICO_CMP_OPPROF_SETTLE_S` (3)
from its readiness to the instant for the peer's declaration; paced_pub slept a second after its open for
the subscriber's declaration on zenoh-pico, where only zenoh-c's build asked the matching status. The fact
both stood for is the publisher's matching status: zenoh-pico's write filter, and wz's, holds the
subscribers the session knows, and a put before the subscriber's declaration arrived reaches nobody.

- `bench_api.h` `bench_wait_matching`: on zenoh-pico and wz a matching listener declared on the
  publisher, the status read once, a wait on a condition the listener signals, the listener undeclared
  before anything is counted; a library of one thread spins its session and reads the status between
  spins; zenoh-c's build reads the status every 10 ms, as before. It answers matched, unmatched in the
  bound, listener refused, or no matching status (a zenoh-pico built without `Z_FEATURE_MATCHING`; the
  default build ties it to `Z_FEATURE_INTEREST`, so such a library keeps no write filter either);
- paced_pub: no sleep; after its publisher is declared it waits for the match up to `-M SECONDS` (10); with
  `-a -` an unmatched publisher is not ready and exits 1, otherwise it says so and puts anyway, so nodrop's
  count shows what was lost. subprofile's window run gives it `-M` its readiness bound;
- op_probe with `-a -`: a put is ready once its own publisher matches, declare-sub, declare-pub, declare-qbl
  and none once a publisher declared for the purpose matches (undeclared before the count), open as before;
- opprofile_trial: count_sub starts through `bench_launch_ready` with `-a -` (its window two stores, it is not
  counted), takes the instant and leaves on its end line as the queryable does; one instant for every
  operation, the guard plus `PICO_CMP_OPPROF_START_MS` from the operation's readiness.
  `PICO_CMP_OPPROF_LEAD_S` and `_SETTLE_S` are gone.

**Not done here.** The dial of the modes that share no instant, and the group's case of the match: 2.1e.

**Expected.** No change to either library: no size or receive Ir effect. The op role's lines of put and
the declares move by nothing a count includes: the listener and the probe publisher come and go before
the instant, and the settle's three seconds of an idle session are gone from both runs alike (they
cancelled). A put's first puts no longer go to a session that has not yet learned the subscriber.

### 2.1e The listener's bound and the group's member, for every mode

2.1d left two guesses. The modes that share no instant (rtt, thr, nodrop, profile, tids, and subprofile's
strace, perf stat and perf record runs) started the dialer two seconds after the listener, a guess of when
its listener is bound: a dial of a port not yet listening fails. And over a multicast group the match of
2.1d waited for a fact the default build never gives.

**The listener's bound.** count_sub says its ready line (`bench_window.h` `bench_say_ready`) once its
session is open and its subscriber declared, with or without `-a -`; without it the line is all that
changes, it reads nothing and listens for `-d` seconds from there. Every mode that starts it waits for that
line before the publisher dials:

- `profile` and `tids`: `bench_ready` on count_sub's output (bound 10 s), NOT-MEASURED with what it said
  otherwise;
- subprofile's whole-process tools: `subprofile_trial` starts paced_pub on the line (bound
  `PICO_CMP_SUBPROF_READY_S`); a subscriber not ready puts why in the run's `.pub`, which the arm reports.
  Its listening time, from readiness, keeps the old four seconds over the span and the slack for the
  publisher's open and its wait;
- `nodrop.py` `trial`: reads the subscriber's pipe for the line with `os.read` (bound 30 s), so
  `communicate` reads on from there; a subscriber not ready is a trial that did not pass. `parity.py`
  imports this `trial`, so the parity matrix's no-drop cells start the same way;
- `rtt` and `thr` run upstream's z_pong and z_sub_thr, which say nothing: `bench_listening` reads the
  same fact off the kernel, a TCP socket in state LISTEN on the run's port in `/proc/net/tcp` or `tcp6`
  (`bench_port_listening`). What follows the dial in those programs is upstream's own (z_ping's pause before
  its first ping), part of the example and not of the script.

**The group's member.** Read in the pinned zenoh-pico: without `Z_FEATURE_MULTICAST_DECLARATIONS` (its
default, and wz's pico ABI keeps the same default) a session sends its group no Interest
(`vendor/zenoh-pico/src/net/primitives.c` @ `|| (zn->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE)`), and a
member's JOIN makes no one declare again: declarations are pushed to a new peer only on a unicast
connection (`vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_interest_push_declarations_to_peer`).
So a publisher that joins after its receiver was ready never hears the receiver's subscriber, its write
filter stays active and its matching status unmatched, while its put goes to the group regardless
(`vendor/zenoh-pico/src/api/api.c` @ `session->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE ||`; wz's
`write_filter_holds_back` the same). Under 2.1d every multicast attempt of opprofile's put and none and of
subprofile's window run therefore ran its readiness bound out and was not measured, and the strace and perf
runs waited paced_pub's ten seconds before they put.

What the group does give is its members: one is listed by `z_info_peers_zid` once its JOIN was heard, on
both libraries. `bench_wait_matching` takes whether the session's endpoint is a group
(`bench_endpoint_is_group`: `udp/` and an address of 224.0.0.0/4 or ff00::/8), and on a group of a build
without multicast declarations waits for a member heard (`BENCH_MEMBER_HEARD`): the list read every 10 ms,
or between spins on a library of one thread. It is an event, within a member's join interval. The
receiver joined and declared before it said it was ready, and the publisher's own JOIN goes to the group
from its open, so a member heard is the publisher's readiness there. A build with multicast declarations,
whose filter is told what a unicast one is, keeps the matching status; zenoh-c's family, whose zenoh
announces subscribers on a group, keeps it too. paced_pub and op_probe pass the flag from their endpoints and
say "no member of the group was heard" when the bound runs out.

**Still a time.** The modes run by their own harnesses keep a settle before the dialer: parity
(`parity.py` `SETTLE_S`, all but its no-drop cells), perf (`perf_matrix.py` `SETTLE_S`) and fanin
(`fanin.py` `LISTEN_SETTLE_S`). They run upstream's programs and wz's over tcp, udp and multicast, so the
fact each needs is per transport (a TCP listener, a bound UDP socket, a group member): a step of its own. And
count_sub without `-a -` still ends by its `-d` seconds, not by the publisher's end.

**Expected.** No change to either library: no size or receive Ir effect. rtt's and thr's medians and the
no-drop rates read what they read; a run starts sooner after its listener is ready, and a slow host delays
a run instead of failing it. subprofile's strace and perf counts of the subscriber lose about two seconds
of idle listening before the dial in every run alike, which the difference of the two counts cancels.
Over multicast, opprofile's put and none and subprofile's window run are measured where they were not.

### 2.1f Each end of a group heard by the other, and every runner on its server's socket

2.1e left three things. Over a multicast group a publisher ready by a member heard says the receiver's JOIN
reached the publisher, not that the publisher's reached the receiver, and the group takes a member's frames
only from a member whose JOIN it heard (`vendor/zenoh-pico/src/transport/multicast/rx.c`
@ `Dropping _Z_FRAME from unknown peer`): the first puts of a run could be dropped by the receiver, a margin no fact
covered. count_sub without `-a -` ended by its `-d` seconds. And parity, perf and fanin started their client sides
after a settle.

**The group's other half.** count_sub on a group (`bench_endpoint_is_group` of its `-l`) says, after its ready
line, `count_sub: heard a member of the group <ms> ms ...` once its own session lists a member (the run's port is
its own, so the member is the publisher); it stops waiting if its input gives a line first. The script waits for
that line (`bench_heard`, 0 at once over tcp, where the receiver accepted the dial) after the publisher's own
readiness and before it writes the instant: opprofile's put and none, subprofile's window run, and subprofile's
whole-process runs, whose paced_pub now takes `-a -` and is written the line `now` (`bench_read_start`: the span
begins when the line is read, no window, no `open_lead_ms`). The members are one fact in `bench_api.h` for every
build (`bench_members`, `bench_wait_members`, a look per build: 10 ms, or a spin of a library of one thread);
op_probe's own peer count is that one.

**The receiver's end.** count_sub has no `-d`: in every mode it ends on a line of its input, written once the
publisher has ended, and then once the publisher's session has left it (`bench_wait_members` for none listed),
because a session takes a peer's close after everything the peer sent before it; `-L SECONDS` (20, past a lease
of 10 s) bounds that wait for a close a group lost, and a bound that runs out is a printed line. profile and tids
start count_sub on a gate (`bench_launch_ready`) and write the end line after paced_pub; nodrop.py's `trial`
gives the subscriber a pipe and writes the end line once the publisher's run returned (`communicate(input=...)`),
with no listening time left over the trial.

**The runners' servers.** `scripts/host-bench/readiness.py` reads the kernel's tables: a TCP socket in LISTEN on
the port (`/proc/net/tcp`, `tcp6`), a UDP socket bound to it (`/proc/net/udp`, `udp6`; a group's member binds the
group's port), a listening AF_UNIX stream of the abstract name (`/proc/net/unix`, `@NAME` with __SO_ACCEPTCON),
waited for while the server lives, up to 30 s. parity (z_pong, z_sub_thr, z_sub, z_queryable over tcp), perf
(`server_socket` per transport: tcp, udp, multicast's group port, the program transport's name) and fanin
(wz_fanin's subscriber over tcp) start their client sides on it; their `SETTLE_S` and `LISTEN_SETTLE_S` are gone.

**Not done here.** The Windows runner (`windows/perf_matrix.ps1`) keeps the plan's `settle_s`
(`WINDOWS_SETTLE_S`): it reads no listener table yet (`Get-NetTCPConnection -State Listen`,
`Get-NetUDPEndpoint` are its facts). perf_probe's group cells keep their one-sided wait (the client lists the
server as a peer): its server roles say no heard line and its client reads no start line, and perf_probe is the
Windows runner's program too, so the line and the start come with that runner's step. fanin's `PUB_SETTLE_S`
is wz_fanin's own wait before its first put, a publisher's match to make in `conformance/host-bench/wz_fanin.rs`.

**Expected.** No change to either library: no size or receive Ir effect. Over a group the counts start where
both ends hear each other, so no put of a span reaches a receiver that drops it; nodrop's counts are taken at the
publisher's leave, not at a listening time.

### 2.1g Runs side by side in one tree

Main ran nodrop, rtt and subprofile at once in one tree; each said "the pico library did not build": every mode
built into the same `target/pico-compare` (the pico build, `bin/`, the logs) and one run's build overwrote what
another was building or reading. The structure now (`pico-compare.sh`, THE BUILD LOCK): one lock file,
`$out/.build.lock`, held exclusive by a build and shared by a run from its start to its end (`bench_lock`); the
libraries, the W arm and the bench programs are built once for a tree (`bench_build`: a stamp of the
commit, the uncommitted changes, the submodules and the settings that choose a build, looked at again under the
exclusive lock), so runs of one tree read the same build side by side; parity, perf, run-text, batch and fanin
build their own arms afresh under the lock (`bench_build_locked`); a run directory carries the script's process
(`bench_run_dir`), so two runs started in one second do not share one. A build waits for the runs that read the
previous one to end; it never writes under them. Two selftest arms hold it: two builders of one set build once,
and a build waits for a run that holds the lock shared.

### 2.1h The integration branch's modes on the one start and build path

The merge of the integration branch (`c313912d8e`) brought modes and rows of other lanes into the two files this
lane had moved onto readiness and the build lock. They ride on that path, none beside it: the build of the
libraries is named by its modes (`rtt`, `thr`, `nodrop`, `profile`, `tids`), so `run-text` and
`subprofile-c` no longer build the pico library they do not read; `subprofile-c` builds the zenoh-c family's
arms under the exclusive lock (`subprofile_c_build` through `bench_build_locked`, as `parity c` builds them)
and its runs start on readiness from `subprofile_bin`, as subprofile's do (count_sub and paced_pub read the
ready, heard and end lines on both families, `bench_api.h`); perf's paced throughput cell starts its publisher
on the subscriber's listed socket. The Python selftest layer rule (`docs/deterministic-tests.md` section 10)
came with the merge: `readiness.py`'s wait read the host's clock in its selftest, so `await_listed` takes the
clock and the sleep it reads its bound on, and the selftest hands its own; the one host fact left, a listener of
the selftest's own read back from `/proc/net/tcp`, is the script's subject, a row of kind `system` with
`socket` alone.

### 2.1i What main's runs of the merged tree found

Three things the merged tree's runs and gates refused, each fixed where it lies:

- `subprofile-c` did not build count_sub against zenoh-c: `bench_api.h` stated zenoh-c's publication,
  subscription and batching but not its threads, so count_sub took the spin of a library of one thread and
  called `zp_spin_once`, which zenoh-c has not. The zenoh-c family now states `Z_FEATURE_MULTI_THREAD 1`: it
  reads its links on tasks of its own, as `bench_member_look` already said.
- A host that keeps perf on PATH and refuses it (`perf_event_paranoid` 4) ended each perf run's subscriber
  before it was ready, a failed run where the fact is a leg not measured. `subprofile_refusal` runs each
  tool's words (`subprofile_words`, the one place they are written, the window run's included) on `true`
  before any run, and a tool the host refuses is `NOT-MEASURED` with the first two lines it said; the other
  tools run.
- The layer gate found `heap_sites.py`'s selftest reaching a process: its attribution reads `node.size`,
  which the gate joins by name to `ap_matrix.py`'s `size` method, as the file imports that module to run
  the routers. The reader and its selftest are now `massif_sites.py`, which imports no runner, and
  `heap_sites.py` only runs the routers and reads each file through it (3.2). And `perf_matrix.py` reached
  a thread: `super().__init__` in `Undelivered` and `NotOffered` is a bare `.__init__`, which the gate
  joins to every `__init__` of the modules the file imports, `capability_cost_gate.Builds`'s thread pool
  among them; the two call `Lost.__init__`, which the gate resolves to `parity.py`.

### 2.1j The zenoh-c family's W arm in the layout its programs were compiled for

`subprofile-c` read W (wz-capi-c) `NOT-MEASURED`, "the larger run did not receive more than the smaller
one", while P (zenoh-c) measured. Neither run had received anything: in every W run (strace and the three
callgrind counts, three tries each) paced_pub dumped core before its ready line, with nothing on its output
but timeout(1)'s report, and count_sub, ready, waited for a publisher that never came. The readiness lines
were not reached, so z_info_peers_zid, z_closure_zid and the matching status had no part in it.

The cause is the build, not the library's answers. `parity_build_c` compiles every program, the benches
included, against the headers of zenoh-c's default arm (`install-zenoh-c-arm.sh nounstable`, no
`Z_FEATURE_UNSTABLE_API`), and built wz-capi-c from `configs/zenoh-c_defconfig` alone
(`wz_config.py --resolve-build c`). The defconfig states capabilities; the layout arm is none, so the
library came out as the unstable arm. There `z_publisher_options_t` carries `reliability` and is 32 bytes,
where the default header's is 24 (`zenoh_commons.h`, the field under `#if defined(Z_FEATURE_UNSTABLE_API)`;
`crates/wz-capi-c/src/publisher.rs`, the same field under `not(feature = "zenoh-c-no-unstable-api")`).
paced_pub's `z_publisher_options_default(&opts)` wrote past its struct on its own stack, and
`z_declare_publisher` read an `allowed_destination` from beyond it. count_sub declares no publisher and
so lived. A zenoh-c of the unstable arm called from a program of the default header would write past the same
struct; the library's answer to these calls is not in question, its build was. The arm rule was already
derived (`wz_config.py --drop-in-features c` over the original's `zenoh_configure.h`, the rule Layer C1cc
builds its oracle's library by), but only written into `record.txt` and not given to cargo.

The structure now: `parity_c_cargo_words` gives cargo the preset's words and the arm of the header the
programs are compiled against, and refuses, saying why, a header absent or one the rule cannot read, where
the run used to record "not derived" and build anyway. `parity c` takes the same build, so its text, heap
and resident-set cells of W are of the arm P is: the unstable surface (the doors and the fields under that
gate) leaves W's library.

### 2.2 The stages

The same names on both arms, each one piece of the get's work. The rows of `op_stages.tsv` place each
function; the wz column names the largest on main (`916c720d8f`), the pico column the largest on
zenoh-pico. A name of an earlier tree keeps its row, so a run of that tree reads with the same rows.

| stage | what | wz (main) | zenoh-pico |
|---|---|---|---|
| probe | the probe's loop, its wait for the final and its two callbacks; the same code on both arms, so it is the read's control | `op_get`, `on_reply_final` | the same |
| entry | the door: arguments, key, parameters, closure, the get's place | `get_inner`, `KeyText::kept` and its drop, `Lender::lend_into`, `GetMoved` | `z_get_with_parameters_substr`, `_z_strstr` |
| register | the pending get: its row or list node, its request id, its deadline, its options | `issue_get`, `SessionTables::begin_get`, `CoopEngine::hold_leg`, `next_up_face` | `_z_query`, `_z_unsafe_register_pending_query` |
| request | the Request encoded, framed, handed to its link and written to the socket | `FrameCursor::append`, `RequestWriter::encode`, `dispatch_network_message_in`, `TxRoute::write_n_msg`, the face's send hold (`hold_faces`, `FacesMark`) | `_z_send_n_msg`, `_z_wbuf_write_bytes`, `_z_request_encode` |
| wait | the read task: what it waits on, its wait for the socket and its wake | the read task's body (`run_body`), `CoopEngine::link_wait`, the clock, `poll_on` | `_z_socket_wait_readable`, `select`, `_zp_unicast_read_task_fn` |
| executor | what the read runs and when: zenoh-pico's executor over its futures (read, lease, keep-alive); on wz a face's turn: its life looked at, its pump stepped, its timers' next due, the facts the step tells the face's place, the drain a frame put off | `CoopEngine::face_turn`, `step_pump`, `TransportTimers::next_due_ms`, `DirectSink::drain_pushes`, `DirectSlot::tell_facts` | `_z_executor_spin`, `_z_executor_get_next_fut` |
| read | the batch read from the stream and walked to its records | `UnicastRx`, `StreamDriver::recv_with`, `walk_records`, `walk_records_in_place` | `_z_unicast_handle_frame`, `_z_unicast_process_messages` |
| decode | the Response and the ResponseFinal decoded | `read_response`, `SceCursor::read_vle_inner`, `read_response_final`, the body and extension reads | `_z_zint64_decode`, `_z_network_message_decode`, `_z_response_decode` |
| reply | the reply handed to its get, admitted under its gate and consolidation, given to the program's callback | `deliver`'s pass, `registry::admit_to`, `hand_lent_reply`, `leg_callback::call` and the key walk, `DirectSink::event` | `_z_trigger_query_reply_partial_inner`, `_z_sample_move`, `_z_declared_keyexpr_move` |
| final | the replies let go, the leg or node ended, the get's row retired, the program told | `leg_callback::end_leg`, `SessionTables::retire_get` and `end_leg`, `Registry::forget_get`, `Lender::give_back` | `_z_trigger_query_reply_final`, `_z_default_deleter`, `_z_sample_clear` |
| deadline | the earliest get deadline found again | none on main (2.5, G4); `Dues` on earlier trees | none (its lease and timeouts are a task's) |

### 2.3 The read on three trees

Instructions per get, the op role's line (not net of the paced loop: the loop's 155 to 165 is in
`probe`), wz and zenoh-pico from the same run each, every tree read with the rules of step G0
(section 5). Runs: `cf6ca0963` `host-20261125T224055`, `b950b95bef` `host-20261126T062354`, main
`916c720d8f` `host-20261128T034036`; the last column is main's wz past pico.

| stage | `cf6ca0963` wz | pico | wz/pico | `b950b95bef` wz | pico | wz/pico | main wz | pico | wz/pico | wz - pico |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| probe | 871 | 865 | 1.01 | 881 | 875 | 1.01 | 881 | 875 | 1.01 | 6 |
| entry | 2,400 | 296 | 8.12 | 786 | 296 | 2.66 | 766 | 296 | 2.59 | 471 |
| register | 1,647 | 1,117 | 1.47 | 1,174 | 1,117 | 1.05 | 1,264 | 1,117 | 1.13 | 147 |
| request | 2,310 | 2,271 | 1.02 | 1,980 | 2,271 | 0.87 | 2,154 | 2,271 | 0.95 | -117 |
| wait | 1,007 | 922 | 1.09 | 628 | 1,031 | 0.61 | 1,686 | 1,214 | 1.39 | 472 |
| executor | 2,626 | 253 | 10.37 | 1,015 | 285 | 3.56 | 1,012 | 340 | 2.98 | 673 |
| read | 1,758 | 1,405 | 1.25 | 815 | 1,415 | 0.58 | 1,208 | 1,430 | 0.85 | -221 |
| decode | 1,758 | 1,730 | 1.02 | 1,267 | 1,730 | 0.73 | 1,249 | 1,730 | 0.72 | -481 |
| reply | 4,058 | 1,430 | 2.84 | 2,480 | 1,431 | 1.73 | 2,626 | 1,430 | 1.84 | 1,196 |
| final | 357 | 1,771 | 0.20 | 255 | 1,771 | 0.14 | 580 | 1,771 | 0.33 | -1,191 |
| deadline | 336 | 0 | - | 118 | 0 | - | 0 | 0 | - | 0 |
| unclassified | 173 | 3 | - | 0 | 4 | - | 1 | 3 | - | -2 |
| **line** | 19,301 | 12,065 | 1.60 | 11,399 | 12,225 | 0.93 | 13,429 | 12,478 | 1.08 | 951 |

The probe stage agrees within 1 percent on every tree: the attribution gives each arm's loop, wait
and callbacks the same instructions, as it should. On `cf6ca0963` the entry stage was the canon check
and the outbound check of the get's key (`keyexpr::canon_key` 778, `outbound_keyexpr` 708), the
reply stage offered each Response to every registry (`dispatch_iteration_event` 888,
`dispatch_event_among` 370) and the executor was twice `b950b95bef`'s; those went between the two
trees.

**What the rules of G0 moved on the earlier trees.** `SessionLinkActions::dispatch_network_message_in`
is the Request handed to its link (called by `issue_get` on `b950b95bef`, by `ask_get_legs`'s send on
main) and had a reply row: 166 per get on `b950b95bef` go from reply to request. The per-record
closure of `walk_records_in_place` carries `FaceDispatch` in its name and fell to the reply's row: 96
per get go from reply to read on both earlier trees. No line moved; `b950b95bef`'s reply excess is
+1,049, not +1,311.

**From `b950b95bef` to main, wz grew 2,030 per get.** The largest move is the read task's: wait and
executor together (what fat LTO folds into the read task's body moves between the two) were 1,643 and
are 2,698, +1,055; read +393, final +325, request +174, reply +146, register +90. The executor's pass of
`b950b95bef` went with section 8 of `c-abi-architecture.md`, and the face's turn that replaced it
costs as much (1,015, 1,012). zenoh-pico's line moved 253 between the two runs (its wait +183), the
host's pace, not its code.

### 2.3a The read through the relay

The relay's runs (2.1a to 2.1c; `host-20261128T044745`, `045402`, `045857`, `061512`, the last below) read
the same stages to a few instructions in every run, one socket read a get on both arms:

| stage | wz | zenoh-pico | wz - pico |
|---|---:|---:|---:|
| probe | 880.7 | 874.8 | 6 |
| entry | 766.4 | 295.4 | 471 |
| register | 1,264.0 | 1,107.6 | 156 |
| request | 2,154.0 | 2,270.9 | -117 |
| wait | 1,644.3 | 751.8 | 893 |
| executor | 1,000.7 | 202.7 | 798 |
| read | 1,200.8 | 1,390.3 | -190 |
| decode | 1,249.0 | 1,730.2 | -481 |
| reply | 2,621.9 | 1,430.1 | 1,192 |
| final | 580.5 | 1,772.2 | -1,192 |
| unclassified | 1.0 | 3.7 | -3 |
| **line** | 13,363.2 | 11,829.6 | 1,534 (**1.13**) |

Ranked by the excess: the read task's turn (wait and executor, one turn a get on both arms) **+1,691**, 2.77
times zenoh-pico's 954; reply +1,192; entry +471; register +156. zenoh-pico's wait and executor fell by 600
from G0's run (its extra reads gone), wz's by 53, as 2.1a expected. The queryable's peer line reads 0.95.

**The turn moved to another lane.** The turn's cost (G2 and G6) and the open (1.17 on the opprofile run of
`9223fdc082`: zenoh-pico 49,777, wz 58,244 per open) are redesigned as structure in the lane
`turn-structure-1128`, the read task's turn and the open path together. Not this lane's to start. What this lane
read of the open, for that lane: wz's open on G0's run (`host-20261128T034036`, 58,134 per open, the same
figure as now; zenoh-pico's open of that run, 206,126, was the pre-readiness idle executor and is no reference)
lies, by function name and with the shared bodies left apart, about 14,200 in the tables and their places
(`lend_session`, `ArenaPlan::put`, `TableLender::lend_stride`, `Arena::cell_spans`, `lend_rows`, `Registry::new`),
9,600 in the link's life machine (`sce_rust_runtime`'s turn, enter, select and exit), 7,100 in the read task's turns
during the open (`link_wait` 1,309, `face_turn` 1,095), 3,800 in the configuration and endpoint, 3,500 in the
reads, 2,200 in the writes and 5,300 in memcpy, memset and the allocator (memcpy 3,168, its largest callers
`assemble` 673, `lend_session` 423, `engine_of` 377, `Registry::new` 274); zenoh-pico's stages of the open
need rules for open in `op_stages.tsv` and one run, the other lane's first step.

### 2.4 What wz still pays more for (main)

| stage | wz past pico | its largest bodies on wz (instructions per get, with the shared bodies they called) |
|---|---:|---|
| reply | +1,196 | `deliver`'s pass over the ended gets 746 (its own 327, a copy of 359, `next_row` 39), `registry::admit_to` 517 (its own 339, `memset` 92 and `memcpy` 57 under it), `hand_lent_reply` 329, `leg_callback::call` 276 with the key walk 254 (`keyexpr_walk` 152, `keyexpr_chunk_intersects` 76, `relate` 26), `DirectSink::event` 149, `take_lent_answer` 78, `Deliveries::within` 64, `Registry::admit_reply` 53, `make_get_call` 50 |
| executor | +673 | `face_turn` 461 (its own 384: the look at the link's life folded in), `step_pump` 172, `TransportTimers::next_due_ms` 124, `DirectSink::drain_pushes` 111 (its own 91, and a hold of the session), `DirectSlot::tell_facts` 103, `pay_site` 22, `LinkSupervisor::read_node` 20 |
| wait | +472 | the read task's body 617 (its own 515), `link_wait` 395 (its own 375), the clock 178 (`now_us`, about 30 a reading), `poll_on` 157 and `poll` 118, `IdleWait::wait` 71, the quiet read's look at its waits 63, `wait_ready` 53 |
| entry | +471 | `get_inner` 206, `KeyText::kept` 162 and its drop 85 (the façade's reply gate's key, G1), `Lender::lend_into` 76, `GetMoved::take` 52 and `adopt` 51, `outbound_keyexpr` 28 |
| register | +147 | `issue_get` 659 (its own 639), `SessionTables::begin_get` 308 (its own 223, the row's slot taken 66, a comparison 19), `hold_leg` 174, `next_up_face` 55 |

wz pays less in request (-117), read (-221), decode (-481) and final (-1,191): no allocation per get
or per reply, no mutex pair per call, a frame read in place.

**The reply's key is judged twice.** The get's row in the session's tables keeps the get's gate
(`SessionTables::begin_get` with `ReplyAcceptance::for_query`), and `SessionTables::admit_reply` admits
a reply by it under the lock, comparing the two texts before any walk
(`reply_acceptance::reply_key_admitted`). The façade keeps the same gate a second time
(`get.rs` `ReplyGate`: the asked key as a `KeyText` and the `_anyke` flag) and `fire_reply` judges
every admitted reply again by `received_reply_is_covered`, which walks with no text comparison first:
the 254 of the key walk, and the `KeyText` kept and dropped per get (247), are that second judgement.
The flag is the same on both: the façade appends `_anyke` to the parameters when the option asks for
any key, and the row's gate reads it back from them (`QueryOptions::effective_accept_replies`). One
fact in two layers (`c-abi-architecture.md` section 5); the row's is the one that stays.

### 2.5 Steps

Each step names the stage it moves and is judged by that stage's row of `stages-get.tsv` and by the
line (D5). The targets are zenoh-pico's stage figure on main's run at most; where
`ir-send-query.md` 4.2 already sets a lower target, it holds.

- **G0. Re-read on main.** Done (section 5): the read of 2.3, every function placed. The closure
  table's row takes 1.08 in place of 1.61.
- **G1. Reply (Q-REPLY of `ir-send-query.md` 6), +1,196.** (a) The façade's reply gate goes: the
  get's row judges the reply's key once, under the lock, as it does now; `fire_reply` hands what the
  row admitted (the key walk's 254 here, and the gate's `KeyText` 247 of entry). A test holds that a
  get asked with `Z_REPLY_KEYEXPR_ANY`, one with `_anyke` written by hand, and a plain one reach the row
  as `Any`, `Any` and `Matching`, and that a reply on a disjoint key reaches no callback. (b) A reply
  held for consolidation `latest` is handed to the callback from the hold it lies in: the copy of 359
  in `deliver`'s pass and the `memset` and `memcpy` under `admit_to` are the read's to name first
  (the held reply or the retired row moved by value), then removed. (c) `hand_lent_reply`'s 329 and
  `DirectSink::event`'s 149 are the lent reply read under the lock and the record's dispatch: one
  dispatch of a Response to the leg its request id's slot names (`take_lent_answer`'s Final path is
  the same look). Target: at most 1,430 (pico); the document's 250 + 200 for the dispatch and the
  final.
- **G2. Executor, the face's turn (section 8 of `c-abi-architecture.md`, 8.14 the quiet read).**
  Judged per turn of the read task, with G6: through the relay a get is one turn on both arms, so the
  stage's figure a get is the cost of one turn. On G0's run wz's turn cost about 2,526 instructions of wait
  and executor (2,698 over 1.068 reads) against zenoh-pico's 925 (1,554 over 1.679): 2.7 times. The
  executor's pass went; what replaced it costs as much. The timers' next due is read again only when what
  it was read under changed (`TransportTimers::next_due_ms` 124 a turn re-gathers the handshake, link and
  wake deadlines at every step); `drain_pushes` holds the session though a get's frames carry no Push: why
  its flag stands is the step's first read; the facts a step tells the face's place (`tell_facts` 103,
  `pay_site` 22) and the look at the life (`face_turn`'s own 384) once per read, not once per step.
  Target, with G6: the sum of wait and executor a turn at most zenoh-pico's, read off the relay's runs.
- **G3. Entry (step 5 of `c-abi-architecture.md`, the thin façade), +471.** The get's key and
  parameters are views lent for the call (the `KeyText` goes with G1 (a)), the closure moved once into
  the get's row (`GetMoved::take` and `adopt`), the get's place the row's handle (no
  `Lender::lend_into` beside the row). Target: at most 296.
- **G4. Deadline (Q-DEADLINE).** Closed by the tree: the session's tables keep the earliest deadline of
  a standing get as gets begin and stop standing (`SessionTables::lower_get_due`, `raise_get_due`), and
  `next_get_deadline` reads it with no walk; the deadline stage is 0 on main (118 on `b950b95bef`).
- **G5. Register (Q-HOLD), +147.** The request id the row's slot index and generation:
  `SessionTables::mint_request` walks every pending row for an id none holds; one hold of the
  session's lock for the whole registration (`issue_get`'s own 639 and `hold_leg`'s 174 are the bodies
  the read names). Target: at most 1,117; the document's 300.
- **G6. Wait, the read task** (new with G0). One reading of the clock per turn, handed to the wait,
  the look at the life and the step (`now_us` 178, about six readings a get); what the wait waits for
  gathered from the facts each face's read told (`SiteFacts`), as `link_wait`'s first branch already
  answers held input, not under the session's lock at every wait (`link_wait`'s own 375); the read
  task's own body (`run_body`'s own 515). Judged with G2 on the sum of wait and executor a turn, which
  fat LTO moves between the two. The figures of 2.3 and 2.4 are G0's run, before the relay: the targets
  are re-read from the first relay run (main's three runs of `opprofile get`), and G2 and G6 take that
  sum against zenoh-pico's in place of 2.4's excess.

Order on the relay's read (2.3a): G2 with G6, the largest, moved to `turn-structure-1128` with the open; this lane
keeps G1, G3 and G5. Before that move the order was: G0 and the relay (2.1a) done. G1 (a) with G3 (they share the gate's key); G1 (b) and (c), G5,
then G2 with G6 (one read task), judged per turn on the relay's runs. Expected after G1, G2, G3, G5 and G6 at their pico targets, on main's other stages: about
10,470 against 12,478 (0.84; this table's arithmetic: the line less 1,196 + 673 + 472 + 471 + 147),
before the document's lower targets. That arithmetic is G0's run; the relay's runs restate it.

## 3. The router's heap peak

### 3.1 What the cell measures

`heap_peak.c`, preloaded into the router (`ap_matrix.py`, workload `heap`): the peak over the
router's whole life of the bytes it holds through the C allocator, as `malloc_usable_size` gives
them; not `mmap` it makes itself, not stacks. The router pair: wz's router (`wz-ap-demo` on the
stock configuration document) against `zenohd` at the pinned version, with upstream's `z_sub_thr`
and `z_pub_thr` as its two clients and 1,024-byte samples, so a difference is the router's. The
figure says how much, not where; no document reads where.

### 3.2 The read: `scripts/host-bench/heap_sites.py` and `massif_sites.py`

`heap_sites.py run --bin-dir <an ap_matrix run's bin directory> --run DIR` runs each arm's router
under valgrind's massif (`--peak-inaccuracy=0`, so the peak snapshot is the exact peak) twice, in
the cell's topology: alone for the phase's seconds (idle: what the open and the listener hold) and
under the stream (load). The peak snapshot is read as a tree of call stacks, and every byte of it is
given to one site, the first frame under the allocator that is not allocator plumbing (the global
allocator, `alloc`, `core`, `std`, `hashbrown`); the sites are summed by crate and by module (the
first two segments of a Rust path), and the load phase is read past the idle phase module by module.
A byte massif left below its threshold is a site named by the plumbing frame above it, so the sites
add up to the peak. The reader is `massif_sites.py` (`read LOAD [IDLE]` reads files already made), and
its selftest (`massif_sites.py --selftest`, a Layer C0 leg) holds the reader and the attribution;
`heap_sites.py` runs the routers and has no selftest of its own (2.1i).

Massif, as `win-budget/heap.md` 1 read the pico preset: the shim counts and cannot say where. Massif
slows the router, so a queue that fills under the real rate
may fill less or more under massif: the cell's figure stays the shim's, and the read says where that
kind of peak lies. Two readings judge how far massif moved it: each arm's massif peak against the
shim's figure of the same arm, and the idle phase, which no rate moves.

### 3.3 The structure that brings it down

The principles are `ap-target-architecture.md`'s (branch `ap-layers-1128`, `d1038fc4af`), A2, A3, A5, A6
and A7, over `c-abi-architecture.md` P3. What follows names, for each kind of heap a router holds,
where the target structure puts it; which kind holds wz's excess is the read's to say (H0), and no
part is estimated before it.

- **R1. A face's transport memory is one reservation at the face's open, sized from the
  configuration.** A router's faces come and go, so "reserved at open" is the face's accept, not the
  router's start: the transmit batches of each priority (queue size times the batch size the link
  negotiated), the receive slots and the reassembly chains, from `TransportRows` of step 6a of
  `c-abi-architecture.md`, lent from one region per face and given back whole at its close. Today
  the writer queue bounds each priority at upstream's queue size (`writer_queue.rs`,
  `DEFAULT_QUEUE_SIZE` 2) in units of `BATCH_BYTES` (65,535) until the session's shape replaces the
  unit with the link's batch size; the transmit pool (`link_tx_pool.rs`), the receive slots
  (`link_rx_pool.rs`), the framing read's destination (`frame_arena.rs`) and the reassembly staging
  (`zero_copy.rs`) are each a pool of their own. The target is one plan per face, read by H0 against
  upstream's pipeline per transport, with no spare beyond the configured counts.
- **R2. Nothing on the data path from the heap (A7).** A forwarded sample lies in the receive slot
  it was read into until the faces it goes to have copied it into their transmit batches; no owned
  message per hop, no per-sample job. The load phase past the idle phase is this part: its target is
  the transmit and receive reservations of R1 and nothing else.
- **R3. The routing tables as rows with versions that share what did not change** (A3, A5;
  `router-table-snapshots.md`). A writer that makes a new version holds the old and the new while
  readers finish; when a version is a whole copy, the peak counts the tables twice. Rows in the
  session's tables, a version a set of changed rows reclaimed by epoch, hold one copy and the
  changed rows.
- **R4. The runtime's own heap is the driver's, placed by policy (A6).** Worker threads, per-task
  cells, timers and the I/O driver are counted in both arms (upstream's router runs on the same kind
  of runtime): the comparison is crate against crate, and wz's tasks per face (reader, writer, lease)
  against upstream's.

### 3.4 Steps

- **H0. The read.** `heap_sites.py run` on a quiet host with the bin directory of the AP matrix's
  last run, both arms. Each wz module's bytes are given to R1, R2, R3 or R4 by what the module is,
  beside the crates of `zenohd`'s peak; the result is the table of this section with figures, and the
  cell's expected ratio after each step.
- **H1** (R1) with `ap-target-architecture.md` S6 (one face lifecycle) and `c-abi-architecture.md` 6a:
  the face's plan and region. Judged by the idle and load phases' transport modules.
- **H2** (R2) with `ap-target-architecture.md` S3 (delivery in place) and S5 (the routing without a
  runtime). Judged by the load phase past the idle phase, and by the AP matrix's allocation cell
  (S0b) at 0 per forwarded sample.
- **H3** (R3) with S2 and S5. Judged by the routing modules of the load phase.
- **H4** (R4) with S7 (drivers by policy). Judged by the runtime crate against `zenohd`'s.

Order: H0 first; then the steps by the share of the excess the read gives each.

## 4. Files

| file | what |
|---|---|
| `scripts/host-bench/op_stages.py`, `op_stages.tsv` | the stage reader and the get's rules (section 2.1) |
| `scripts/pico-compare.sh` | `opprofile_stages`: the stages written beside the line; `opprofile_trial` and `subprofile_window_trial`: runs started on readiness by the shared `bench_*` helpers (sections 2.1b, 2.1c); the build dispatch names `rtt` and `thr`; every other mode's dialer on its listener (`bench_ready`, `bench_listening`, 2.1e); the zenoh-c family's W in its programs' layout arm (`parity_c_cargo_words`, 2.1j) |
| `scripts/host-bench/bench_window.h`, `count_sub.c`, `paced_pub.c` | the start on readiness: the ready line, the instant and the end line (2.1c); count_sub's line said always (2.1e); the line `now`, count_sub's member heard and its end on the line and the publisher's leave (2.1f) |
| `scripts/host-bench/readiness.py`, `parity.py`, `perf_matrix.py`, `fanin.py` | the server side's socket listed by the kernel, per transport, which the client side starts on (2.1f); the wait's clock handed (2.1h) |
| `docs/deterministic-tests/python-system-layer.tsv` | the row of `readiness.py`, kind `system`, `socket` (2.1h) |
| `scripts/host-bench/bench_api.h` | `bench_wait_matching`: a publisher's first subscriber by its matching status (2.1d), on a group a member heard (2.1e); the members listed on every build (2.1f) |
| `scripts/host-bench/nodrop.py` | a trial's publisher started on count_sub's ready line (2.1e) |
| `scripts/host-bench/get_relay.c` | the get's link (section 2.1a), its port the system's (2.1b) |
| `scripts/host-bench/op_probe.c` | `-a -`: the instant read once ready, a get's queryable known first (2.1b); the queryable ends on a line (2.1c) |
| `scripts/host-bench/heap_sites.py`, `massif_sites.py` | the router's heap peak by site: the runs, and the reader with its selftest (section 3.2, 2.1i) |
| `scripts/run-ci.sh` | the Layer C0 legs of the selftests (op_stages, massif_sites, readiness) |

## 5. Steps landed

The instrumentation of 2.1 to 2.1j, G0's rules and H0's reader (3.2) are on main; each subsection
names what its step does.

## 6. The read task's turn and the open, by structure

Status: design, 2026-11-28, on int-1128m `a3c33c58ac`. Nothing was built or run by this lane. The
figures are the callgrind files of two opprofile runs left on the measuring host, read function by
function (exclusive costs, the larger run less the smaller over the operations the larger did past
it, every fat-LTO node of one name summed): the get through the relay (2.1a), `host-20261128T061512`
on `2a30722364`, W 13,363.2 against P 11,829.6 (1.13), `recv` 0.999 a get on W and 0.998 on P; and
the open, `host-20261128T034036` on `916c720d8f`. G2 and G6 of 2.5 are this section's.

### 6.1 What a turn of the read task does for one get

Through the relay a get is one readable event on the querier's one face: its Response and its
ResponseFinal in one batch. The stages wait and executor of that run are the turn: W 1,644.3 + 1,000.7
= 2,645 a get, P 751.8 + 202.7 = 955 (2.8 times). By function, W, a get:

| part | function | own a get | what it does | does one readable event need it |
|---|---|---:|---|---|
| the task's loop | `run_body` (`ReaderBody::run` with `read_faces` and `read_quiet` folded in) | 496 | a whole read: the face table walked, the slots tried, the deliveries entered, the wait handed back, the ports and jobs asked, the quiet read entered again (its slots taken, its set gathered under the lock) | no: one pass of the run |
| the look at the life | `CoopEngine::face_turn` (`life_turn` folded in) | 384 | under the session's lock: the face's end facts, the wait handed back, the clock, `next_input`, and, the ledger being owed, the bookkeeping: `sweep_gets`, `read_matching` (42 more, as `matching.moved` saw the count move), the face's rest mark, `settle_ledger`, `quiet_until` | no: the link is up and nothing of its life moved |
| the wait worked out | `CoopEngine::link_wait` | 375 | the faces walked for held input, the session's lock, `idle_wait`: the wait set gathered again and the deadline found again | no: the run keeps its set |
| the waits | `poll_on` 152, `poll` 48, `IdleWait::wait` 71, `PosixWaits::wait_ready` 50, the run's look at what its wait found 59, `LinkSupervisor::waited` 34 | 414 | two waits a get: the run's (on its kept set) and the whole read's (its set written anew) | one: the run's |
| the step | `step_pump` 153, `TransportTimers::next_due_ms` 114 | 267 | the pump's own due checked, the Router lent, the batch taken; the pump's deadlines gathered again after the step | the step, yes; the deadlines only where the step moved one (8.14.6 Q3) |
| the facts | `DirectSlot::tell_facts` 84, `pay_site` 22, `LinkSupervisor::read_node` 20 | 126 | what the step left of the link told to the face's place | only what moved |
| the drain | `DirectSink::drain_pushes` | 91 | the session held again for `Registry::settle`, owed because the ResponseFinal set `after_pushes` (`engine/direct.rs:424`) | no: a Final stages nothing for the face's peer |
| the clock | `PosixClock::now_us` 108 and `clock_gettime` 77 under it | 185 | six readings a get | one |
| the session's lock | `CoopEngine::live` (eleven takes a get) and `LiveCore` | about 200 | each take above | the dispatch's, and one for the pass's owed question |

**Why a get makes a whole turn.** The quiet read of 8.14 is already the readiness-driven loop: one
wait on a kept set, one clock reading a pass, the ready face stepped with its slot held, no look at
its life. A get leaves it: `Registry::gets_mut` reaches the face's pending gets through
`Registry::face_mut`, which counts a write of the face's peer tables (`writing`,
`engine/registry.rs:937-939`, `1112-1118`, `1220-1225`), and `hold_leg` takes it for every leg
(`engine.rs:11224`). The count is what `Core::seen` hands the ledger (`engine.rs:5863-5868`), so the
run's next pass finds `ledger.owes` (`engine/direct.rs:2770`) and returns, and the next read is a
whole one: `link_wait`, a look that runs the bookkeeping (`direct.rs:3317`), and the quiet read
entered again. One fact in two layers: a leg is the session's own ask, held in the face's table of
gets, and nothing read off the peers' declarations depends on it, yet it moves the count those
answers are cached by: the matching listeners are read again (`direct.rs:3366`) and the session's
send epoch (`engine.rs:6897`) moves, so a write filter's planned put is planned again after every
get. The read side was already made to write nothing for a reply (`DirectSink::event`'s Lease and
KeepAlive arms, `Registry::split_unwritten` for the Response and the Final); the issue side was not.

### 6.2 The turn as an event loop

The target is the textbook loop, which the quiet read is for a quiet session and which every turn
becomes:

- **One wait, a ready set.** The run's kept set (every face's link, the ports, the session's wake)
  waited on with nothing held; what it returns is the ready set.
- **A handler per source.** A face's link ready: its slot taken, one step, what the step left
  handed out, the slot let go of. A port ready: the whole read, which accepts. The wake ready: the
  whole read. The wait's timeout: the timer that fell due, and only that one: a face's pump (its
  own service), the bookkeeping's due (the gets' deadlines, the links' due), a job, the run's bound.
- **The clock once a pass**, read after the wait and handed to every handler of the pass.
- **Nothing the event did not touch.** No walk of the faces for held input, no wait set gathered
  again, no look at a life that did not move, no bookkeeping that no count it follows moved. What
  the bookkeeping follows is the peers' declarations, the face table's moves and time; a get's leg
  is a timer (its deadline lowers the ledger's due, `Ledger::owe_leg_due`) and its end is the
  delivery's (`gets_ended`), neither a write of the peers' tables.

### 6.3 Steps of the turn

Each is judged by the stages wait and executor of `scripts/pico-compare.sh opprofile get` through the
relay (a get is one turn on both arms), and by the subprofile's receive, which no step may raise.

| step | change | removes a get | wait + executor after |
|---|---|---:|---:|
| T1 | a leg held in a face's table of gets is no write of the face's peer tables (`Registry::gets_mut` reaches the face's tables with no count); the run's deadline is lowered at each pass to the ledger's due, so a get asked during the run bounds the run's next wait as the whole read's wait bounded it | the whole read a get: `link_wait`, the look and its bookkeeping, the second wait, the quiet read's entry, `read_matching`, three clock readings, about four takes of the lock: 1,200 to 1,400 | about 1,300 |
| T2 | 8.14.6 Q4: the pass's owed question (the ledger's due and counts, the jobs' next due, the ports to ask, a retraction owed) held as atomics by their writers under `&mut Core`, read with no lock | the pass's take of the session's lock: 150 to 250 | about 1,100 |
| T3 | 8.14.6 Q3: the step keeps the pump's due between its services, re-read only where the step armed or moved a timer (a count the pump keeps); the facts told only where they moved | `next_due_ms` and most of `tell_facts`: about 150 | about 950 |
| T4 | a ResponseFinal puts off no drain: the Final ends its leg and stages nothing for the face's peer, so `after_pushes` is not set by it; first read: what `Registry::settle` drains, against every record a Final can follow in a frame | `drain_pushes` and its take of the lock: 100 to 190 | about 850 |
| T5 | a timer armed from another thread earlier than the run's deadline (a get's deadline) wakes the run through the session's wake in its kept set, so the session's wait bound stops being the latency of such a deadline | none: a latency row | |

After T1 to T4 the turn is at zenoh-pico's 955 or under, and the querier's line about 12,000 against
11,830 before G1, G3 and G5. The size moves by tens of bytes either way: T1 removes `face_mut` and adds
one comparison to the run's pass; T2 and T3 replace reads under the lock by loads.

### 6.4 The open, by stage

W 58,133.7 an open (`host-20261128T034036`, 100 opens past 20). zenoh-pico's arm in that run is not
read: 14 opens past 20 in the window (119 late), 206,126 a counted open, its executor's idle spin
among it; the brief's P 49,777 against W 58,244 is from a run this lane did not find on the host. W's
open by what each function is, exclusive, an open:

| stage | an open | the largest bodies |
|---|---:|---|
| the region: its plan and the tables lent from it | about 13,100 | `lend_session` 1,381, `ArenaPlan::put` 1,320, `TableLender::lend_stride` 1,116, `Arena::cell_spans` 867, `Arena::lend_rows` 840, `Registry::new` 823, `RawRows::retain` 637, `lend_seqs` 573, `ArenaPlan::put_entities` 530, `seq_bytes` 482, `ArenaPlan::lay_out` 428, `TableLender::cell_spans` 357 |
| the link's life, interpreted by the SCE engine | 9,772 | `enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows` 1,053, `Turn::take_event` 997, `exit_active` 718, `EngineHost`'s store 605 and queue 465, `exit_states_from_rows` 458, `UnicastLink::input` 441, `entry_path` 422 |
| the dial, the handshake's receive and send, the first turns | 9,294 | `link_wait` 1,309, `face_turn` 1,095, `UnicastRx::dispatch_datagram` 800, `StreamDriver`'s receive 796 and send 500, `FaceRecords::dispatch` 500, `open_links` 489, `TxLender::acquire` 324, the waits about 470 |
| the handshake's codec, the first declarations read, the timers | 5,703 + 826 | `read_control` and `read_control_in_place` 790, `read_declare` 526, `TransportTimers::next_due_ms` 466, the lease's frame writer about 600, the first declarations dispatched (`dispatch_event_but_samples` 489, the remote subscribers' table 337) |
| copies and fills | 3,686 | `memcpy` 3,168, `memset` 465 |
| the configuration and the endpoint's text | 3,146 | `strtoul` 485, `kept_text` about 530, `from_utf8` 228, `getaddrinfo` 212, `zp_config_insert` 212, `read_dial_host` 205, `inet_aton_end` 138, the formatting of a number |
| the read task's thread | 1,609 | `pthread_create` 259, its join, its stack and TLS, the cancellation points |
| the rest | about 9,900 | the close the probe makes after each open (`close` 274, `end_links` 230), `assemble` 434, `step_pump` 433, `z_open` 430, `drive_link` 427, `place_link_session` 378, `tell_facts` 319, the clock 496, `open_request` 275, `last_placed` 249, the allocator under `getaddrinfo` and the thread 980 |

The rows are names placed by what each function is, one run, no rules of `op_stages.tsv` (that table
has no rows for open; O0 writes them).

**What the open does more than once.** The region's plan is worked out at every open: the stride of
every table and the span of every cell are computed again from the build's limits and the few
configuration values that size rows, table by table and cell by cell (`cell_spans`, `lend_seqs`,
`seq_bytes`), though they are a function of the build and of those values alone. The endpoint's text
is written by the door (`kept_text`) and read again by the dial (`read_dial_host`). The engine's
parts are built and then moved into their places (`memcpy` 3,168, the largest single body). The
link's handshake is a linear path walked by an interpreter of row tables, an input at a time.

### 6.5 Steps of the open

| step | change | expected an open |
|---|---|---:|
| O0 | the read: rows of `op_stages.tsv` for open by these stages, the callers of `memcpy` and `memset` by call arc (the moves the open makes), and which of the region's bodies run per table and which per cell | none |
| O1 | the region's plan once: each layer's rows a constant of the build (`TransportRows`, `SessionRows`, `PlaceRows`, 6a of `c-abi-architecture.md` section 5), the configuration's counts multiplied in once, each table lent at its offset with one bump and no walk of its cells | -6,000 to -9,000 |
| O2 | each part built where it lies: the engine's parts written into their places as `Placed` writes a row, none built on the stack and moved | -1,500 to -2,500, by O0's read |
| O3 | the endpoint parsed once: the door converts the locator into the dial's typed endpoint, which the dial takes as it is (the doors lane's configuration reader, one owner) | about -500 |
| O4 | the link's handshake as compiled transitions, not interpreted rows: an SCE change reviewed by an SCE session, then a pin move (`sce-seam.md`, step T) | -4,000 to -6,000, SCE's |
| O5 | the open's first turns are the read task's turns, and shrink with T1 to T3 | about -500 |

Order: T1 first (the largest and the one that is a fault of the structure: a fact counted in a layer
that does not own it), T4 after its read, then T2 and T3 (8.14.6 Q4 and Q3), T5; O0 before O1 to O3.

### 6.6 Steps landed

T1 to T5 of 6.3 are on main, as far as the paragraphs below say; their commits hold the code and
the tests.

**What T4 read.** `Registry::settle`, which a drain runs, reconciles the face's subscribers with
what the application registered (`wz_interest_answer`) and flushes what was staged for the face's
peer: the query replies, the declarations' replies and the gets' prunes
(`SlotObserverOf::flush_pending_replies`, `wz-session-core/src/slot_observer.rs`). A ResponseFinal
ends a leg (`Registry::end_get_leg`): the face's `GetLegs` and the get's row in the session's
tables, both the session's own asks, through `split_unwritten`; the engine's `Gets` stage no prune
(`RequesterTables for Gets`: `has_finalized` false, `drain_prunes` empty). So a Final stages
nothing a drain flushes, and in the direct form a Response already owed none (its arm hands the reply
out and returns to `deliver`). A subscriber the application declares, from a reply's callback or
anywhere, is settled by its declaration (`Core::settle_faces`) through the face places its operation
holds, and a read's step holds no send place; only a try that finds a face's place held
(`wire.try_session`, the form of one send place) leaves the settle to the face's next record that
drains, which a Final no longer is. That residue is O-T4: such a settle is to be owed to the face's
place as a debt of its parts (`FaceSite::owe`, paid by whoever holds it under the session's lock),
not carried by whatever record comes next, which today a keep-alive is not either.

**What is left of the turn, as read in the code.**

- **T5** landed (`a146326470`, its wake moved to the open by `7fa6e0bbf6`). The ledger
  holds the waker (`Ledger::watching`) rather than answering the asker whether it lowered the due:
  the fact that a lower due must reach the read is the ledger's, and every asker (a link's leg, a
  group's, the session's own, a liveliness snapshot) holds its leg through it. Expected: no figure
  of the get through the relay moves (its gets are answered within one deadline, so the due stands
  and nothing wakes). The text: `wake_reads` and its two calls went; what T5 still costs over
  this lane's base is the stack's wake itself (`PosixWaits::wake`: the eventfd, or a pipe, its
  waker's four functions through `Arc` and its drain), linked now in every build with `threads`
  and `query` where `time-base` alone linked it before, one compare and wake in
  `owe_leg_due`, and the wake named beside the links in each wait. That is the least a wake from
  another thread is on POSIX: the descriptor a wait polls, and a waker that outlives no one, which
  is what the `Arc` is for (a waker over the bare descriptor could write to a number a close
  freed for another socket). The open does one more system call and one allocation, which the
  read task's start no longer does; a session started by the program costs the same. That allocation
  is the stack's (`LinkWaits::wake`), outside the plan the open lays out; laying it in the
  session's arena asks a `LinkWaits::wake` that writes the wake where the plan lays it, and a
  waker none of whose clones outlives the session, which the clock word's clone
  (`ClockMoves::watch`) does today. Open, beside the whole read's wait below.
- **The count a step after the look moved, in the whole read** (open). `7ae7f968e5` keeps the
  quiet run from waiting on it, but the whole read after it waits too: `Core::idle_wait` bounds
  its wait by what falls due in time and by the session's bound, not by a count the last step
  moved, so the bookkeeping a peer's declaration owes (the matching listeners read again among it)
  is served by the next look after that wait. The turn's order is the cause: the look (the
  bookkeeping and the life) comes before the step that reads the input, so what the step moves is
  served a turn late. The textbook order is wait, step, then the bookkeeping the step's events and
  the time owe, then the next wait's bound; a zero bound in `idle_wait` while a count moved would
  also serve it, but a read task that finds a face's slot held waits through the same
  `idle_wait` (`held_elsewhere`) and would spin while that read's callback runs. Not landed; it
  is the next step of this lane after O0.
- **T2** (8.14.6 Q4). The owed question can be read without the lock only from words that lie
  outside the lock (`Core` is reached through a mutex), so each writer of the ledger, of the face
  table's moves, of the registry's written count, of the tickers and of a retraction owed must
  write its word through a handle it is handed: a change of every writer's signature. A word
  published at each release of the session's lock instead would cost every take of the lock the
  whole question, more than the pass's one take it saves. Not landed.
- **T3** (8.14.6 Q3) changes the pump's due in `wz-session-core`'s drive; not begun.
- **O3** (the endpoint parsed once) is the doors lane's: the text is read by its configuration
  reader (`wz-capi-pico`'s `endpoint.rs`, `kept_text`) and again by the dial
  (`locator_text.rs`, `read_dial_host`); one owner converts it to the dial's typed endpoint, and
  that owner is the reader's lane. O4's request is `sce-seam.md` section 10. O0 to O2 wait for an
  opprofile open on the readiness harness, the P column of the run read here not being a figure.
  The harness measures the open now; O0 is a read of that run's callgrind files by function and
  call arc, which lie on the measuring host and are read where the run is (this lane reaches no
  host), and O1 and O2 are written from O0's read, not from the estimates of 6.5.

### 6.7 The open by stage on int-1128m, and the open doing each job once (lane open-path-1128)

Status: O0 read, O1 and O2 written, 2026-11-28, on int-1128m `9817c64957`. Nothing was built or
run by this lane. The figures are main's run of `scripts/pico-compare.sh opprofile open` on
int-1128m (`host-20261128T094002`, the wz arm the size gate's `pico-client-coop-nostd` with
`abi/peer` and `abi/multicast-transport`, so `runtime-plan`): P 50,004 against W 58,448 an open
(1.17), read from its files `open-{P,W}-{20,120}.callgrind` and their `inclusive-{no,yes}` tables,
an open being the 120-run less the 20-run over 100, every fat-LTO node of one name summed, call arcs
read with `callgrind_annotate --tree=caller` and `--tree=calling` on the same pair. These are the
files O0 asked for; a re-read after a step needs the same four files of the run on its tree.

**O0: W's open by stage**, exclusive an open, and the roots inclusive:

| stage | an open | what it is |
|---|---:|---|
| the region's plan walked at the open | 3,051 | `ArenaPlan<0>::put` 1,320, `put_entities` 494, `seq_bytes` 482, `lay_out` 374, `put_table` 256; `ArenaPlan::count` 2,829 inclusive, called from `lend_session`, the rest `lay_out_open` inlined there |
| the tables lent from the arena | 6,916 | `lend_session` 1,090 own, `TableLender::lend_stride` 972, `RawRows::retain` 638, `Arena::cell_spans` 748, `Arena::lend_rows` 798, `lend_seqs` 379, `TableLender::cell_spans` 340, `Registry::new` 448 own (4,662 inclusive, `lend_set` 1,260 of it) |
| the link's life interpreted by the SCE engine | 8,161 | `enter_states_from_rows` 1,334, `Turn::run` 1,110, `select_transition_from_rows` 982, `Turn::take_event` 952, `exit_active` 707, `EngineHost` 996, `entry_path` 422, `exit_states_from_rows` 345, `open_turn` 260 |
| copies and fills | 3,627 | `memcpy` 3,158 by caller: `assemble` 673, `lend_session` 423, `engine_of` 377, `Registry::new` 262, `place_link_session` 208, `read_declare` 195, `with_dial` 142, `init_core` 125, `open_request` 125, `FrameCursor::append` 119, `z_open` 106; `memset` 469 |
| the endpoint's text | 965 | read three times: the door's check (`checked_endpoint`, `kept_text` 429 inclusive), the engine's row (`write_text` 553 inclusive, its `engine_text` 429), the dial (`read_dial_host` 401 inclusive, from `dial_step`); `find_byte` 460 of it, two scans of each reading |
| the host's resolver | 835 | `getaddrinfo` 960 and `freeaddrinfo` 114 inclusive under `dial::begin`, `inet_aton` and `strtoul` inside it: zenoh-pico's link hands its host to the same resolver (its `strtoul` is 1,043 an open), so this is the preset's and not a cost of wz's own |
| the allocator | 842 | `malloc`, `free` and their bodies |

Inclusive: `z_open` 51,529; `open_links` 31,967 (the dial, the handshake, the first turns);
`assemble` 16,760, of it `lend_session` 12,152; the read task's start 1,065; `open_request` 1,023.

**The open doing each job once.** Each job of the open is a function of facts known at one moment,
and is done at that moment and not again:

- **O1, the plan once.** The region's plan is a function of the session's shape (`PlanShape`) and
  its limits alone. A build that knows a shape and its limits when it is compiled lays that plan out
  then (`ArenaRegion`, `OpenRegion`); a build that may listen, join a group or state a policy
  (`runtime-plan`) laid out every plan at the open, the dial role's among them, though its shape
  and its limits (those a config that states none opens under) are the build's. The open is now
  handed the build's region and the ABI's places beside it (`PlanFrom::RegionElseConfig`): the
  engine asks the region's admission of the config once and takes the region whole where it admits
  it (`OpenFrom::Admitted`, `ArenaRegion::lay_admitted_on`), and lays any other config's rows out
  at the open as before. A region keeps its plan in the open's form where the open lays its plans
  out (`RegionPlan`, the plan that lists no row), so the build's constant holds no table of rows.
- **O1b, the walk out of the image.** Where every shape a build opens is a region (the pico preset's
  are few: the dial role, a `tcp/` or `udp/` listener with and without a dial, a group), the walk
  of the rows leaves the image; that asks the build script to tell the plan's moment (`runtime-plan`)
  apart from where the tables lie (`wz_lent`), which today one feature decides.
- **O1c, the tables lent at their offsets.** The plan already summed every table's span and the
  arena is reserved at that sum, so every lend succeeds by construction: each table can be lent at
  the offset the plan gives it, with no per-table check of the room or the ceiling and no refusal
  to keep (6,916 an open, most of it that bookkeeping).
- **O2, the endpoint read once.** The door reads each unicast endpoint as pico's link of its scheme
  reads it (`checked_endpoint`) and now answers what it found (`endpoint::Kept`): the text is its
  own kept text, or the reading makes another. The open hands the engine the reading that verdict
  names (`Kept::reading`): where every text is kept as written the engine writes each as it is
  (`open_source::as_written`) and reads none again; a text with no config and no metadata is its
  own kept text and is answered where it lies, with no copy into a row of the stack.
- **O3, the config reader the one owner of the endpoint.** The dial reads the row's text again
  (`read_dial_host`) and `open_on_coop` reads the config's two endpoint keys again
  (`endpoint_keys`); one owner (the doors lane's configuration reader) converts the locator into
  the dial's typed endpoint, which the dial takes as it is.
- **O4**, the link's handshake as compiled transitions, is SCE's (`sce-seam.md` section 10, its
  figures now this run's 8,161).
- **O5**, the open's first turns, shrinks with T1 to T3; **O6**, each part built where it lies
  (6.5's O2), is read off the `memcpy` callers above: `assemble` and `engine_of` move the
  engine's parts, `lend_session` and `Registry::new` the tables' heads.

**Expected.** O1: the walk of the dial role's plan leaves every dial role's open, `ArenaPlan::count`
2,829 and `lay_out_open`'s rows, for the admission (`PlanShape::of` and two comparisons) and
one copy of the plan's sums: about -2,800 to -3,100 an open. O2: the engine's reading (429) and
the check's copy into the stack's row: about -600. W from 58,448 to about 55,000 against P 50,004
(1.10). The subprofile's receive: no step of a receive moves. The text: the admission, the
comparison of the limits and `take_on` now linked in a `runtime-plan` build, and the region's
constant (its sums, its layers' rows, its shape and limits, no list of rows) in its data: about
+1 KB on the preset cases that listen or join a group, until O1b takes the walk out.

### 6.8 Steps landed (open path)

O1b and the steps after it are on main, as far as the paragraphs below say; their commits hold the
code and the tests.

**O1 taken off, O1b begun.** `c5c74da24e` alone grows the preset cases that listen or join a
group by about 1 KB for its -3,000 an open, so it was reverted (`f990eb1d87`) and comes back with
O1b, under which the preset case shrinks too.

**O1b-2, what is left.**

1. `wz-capi-coop`: `listen` and `group` no longer name `runtime-plan`; a build of either lays its
   plans out by a region and lends its tables (`wz_lent`). The walk (`ArenaPlan::count`,
   `OpenFrom::Config`, `CoopEngine::open` and its kin) stays `runtime-plan`'s; the crate's
   tests keep it through `test`. Read before: `tests/on_use.rs` near its line 266 names a build of
   both features, and every test reached with `listen` that calls `OpenPlan`, `blank` or
   `take_on`, which are `runtime-plan`'s alone.
2. `PlanFrom::Regions(&'static [OpenRegion])`: the engine asks each region's admission in order
   and takes the first that admits the config (the shape is the engine's to read, not the ABI's),
   refused under the first region's refusal where none does. A region's place in the list is a
   build constant; the regions keep their plans in the form without a list of rows (`RegionPlan`
   of `c5c74da24e`, taken again by cherry-pick).
3. `wz-capi-pico`: `peer` no longer names `wz-capi-coop?/runtime-plan` (`config-policy` still
   does), and `OPENS_BY_REGION` is every build of the cooperative engine without `config-policy`.
   The preset's shapes, each a region over `HostLinks` (and over `AppLinks` with
   `app-transport`), as `open_on_coop` makes the config: the dial role (`MAX_STATIC_CONNECT`
   dials, no face besides), a `tcp/` listener that dials (faces `admitted_faces - 1`) and one that
   does not (faces `admitted_faces`), the same two on `udp/` where the build has `udp-listen`
   (`PlanShape::udp_listens`), and a group (`groups` 1, `group_batch` the multicast batch, no dial).
   A config of limits other than the opening limits is refused under `LimitsDifferFromBuild` as a
   client build's is; a peer build with `config-limits` and without `config-policy` opens under
   the preset's bound, as a client build of it does.
4. `config-policy` builds keep the walk and take O1's `RegionElseConfig` over the same list.

Measured by: the size gate's preset cases (the walk's text against the regions' data: a region
without a list of rows is its layers' rows, its sums, its shape and its limits; read the walk's
bytes off `size_ledger_gate.py --explain` before step 3 to know whether five regions are under it,
and keep one copy of the limits for every region where they are not), `opprofile open`
(`ArenaPlan::count` and `lay_out_open`'s rows gone from every preset open, about -3,000 an open),
and `subprofile`'s receive, unchanged.

**O1b-2 landed, and the open-only-by-region rule.** Main's ruling on the open question: no
behaviour changes for a limit a config states. A build with `config-limits` (`host-peer-ext`)
keeps the walk as the fallback for a config whose limits no region was laid out
under. A build without it (the zenoh-pico preset turns it off) has no config that can state a
limit, so its open takes a compile-time region only and the walk leaves the image. The rule is
written once in wz-capi-pico: `OPENS_BY_REGION` is every build of the cooperative engine that has
neither `config-policy` nor `config-limits`, and `config-limits` now names
`wz-capi-coop?/runtime-plan` as `config-policy` does. One consequence: a client build with
`config-limits` and without `config-policy` used to refuse a stated limit
(`LimitsDifferFromBuild`) and open its tables at the preset's bound. It now opens a stated limit
from its rows at the open, and opens at `PICO_PRESET` the way every build with the key does. No
named preset is that build.

**What the package moves (O2, O1b-1, O1b-2, against `9817c64957`), expected, not yet measured.**

- Open Ir (`opprofile open`, whose wz arm is the preset client with `abi/peer` and
  `abi/multicast-transport`, now a region-only build): `ArenaPlan::count` (2,829 inclusive) and
  `lay_out_open`'s rows go. In their place come the admission (`PlanShape::of`, a comparison of
  the dial role's shape, one comparison of the limits) and one copy of the region's plan. About
  -2,500 to -2,900 an open on top of O2's measured -690: W from 58,448 to about 55,000 to 55,300
  against P 50,004 (1.10 to 1.11).
- Receive Ir (`subprofile`): no step of a receive moves.
- The size ledger's areas (function bytes): the API twin (peer, group, no `config-limits`) drops
  the walk's runtime code (`lay_out` and `put`, `put_entities`, `seq_bytes` and `put_table`
  as called at run time, `lay_out_open` at run time, `from_config`, the config arm of
  `lend_session`, `CoopEngine::open` and its kin) and gains `OpenRegions::admitted`. The
  client case keeps the same function bytes give or take the admission's loop (tens of bytes),
  so its +189 from O2 stands. Nothing in O1b-2 takes bytes off a client, which never had the walk.
- The capability-cost gate's whole text (`size`'s first column, so `.rodata` too): each region
  is a `ShapeRegion` constant in `.rodata` (an `ArenaPlan` with no list of rows, a `PlanShape`
  and two words of places, about 0.5 KB), with one `SessionLimits` for the set. The twin has four
  shapes (no `udp-listen`, no `app-transport`), about +2 KB of data against the walk's code. The
  net is the walk's bytes less about 2 KB. If `size_ledger_gate.py --explain` shows the walk under
  about 2 KB on the twin, the next step is to share the regions' common rows, not the limits,
  which are already shared.

**The package's reds at `73c24614cb`, and their repair.** Main's verification of the package found
three; each is repaired at its cause.

1. `resolve_policy` was built for `listen` and `group` but read only by an open laid out from
   its config (`runtime-plan`, the crate's tests) and by `PlanShape::of` where a session that
   takes faces keeps the round (`wz_round`). Once `peer` stopped naming `runtime-plan`, every
   build with `listen` or `group` and no round (the pico peer, `app-transport,group`, the API
   twin) carried it unread under `-D warnings`. Its `cfg` is now the union of its readers'.
2. `an_open_by_a_set_of_regions_takes_the_region_of_its_shape` (`runtime-plan`) dialled a second
   session at a stand-in whose one session the first open's close had ended, and waited on an
   address no session answered. A stand-in serves one session (`held_keys` drops it and makes
   another for the same reason); each open of the test that dials now has its own.
3. The client case measured 184,762 against the base's 184,183: +579, of which O2 is +189. The
   expectation above (the same function bytes, give or take a loop) was wrong. `assemble` matches
   every arm of `PlanFrom` whatever the ABI hands it, so the client's image carried two
   admissions: `PlanFrom::Region` (`OpenRegion::admit`, which no ABI used any more) and
   `PlanFrom::Regions` (`OpenRegions::admitted`, a loop over a slice whose length is read at
   run time, with the first refusal kept), each with its own inlined `PlanShape::of` and
   equality of `SessionLimits`. The repair makes the number of regions a fact of the type: the
   open is made for the type of the regions it is handed (`PlanFrom<S>`, `OpenStorage<S>`,
   `S: RegionSet`), wz-capi-pico hands its `OpenRegions<[_; PRESET_SHAPES]>`, and a client's
   set of one shape is admitted by one comparison of shapes and one of limits, the loop folded
   away when the set's number is one. `PlanFrom::Region` is gone: a region alone is a
   `RegionSet` too, opened through `Regions`, and an open by its config alone pins the default
   type of regions (`PlanFrom::config`).

Expected after the repair, not yet measured: the client case's function bytes back to the base's
plus O2's +189, give or take a test of whether the one region was laid out (the region's
`Result` is data the engine reads through a reference, which no compile-time fold reaches; about
ten bytes). The receive's Ir does not move (no receive step changed). The open's Ir loses the
second admission's call and the loop's control on the client. A peer or the API twin builds one
admission for its number of shapes (three to six), where the loop may be unrolled; the walk it
replaced is far larger.

**Main's measure of the package at `372dd6faf2`, and its two reds.** Against `9817c64957`: open Ir
58,448 to 53,548 (W/P 1.17 to 1.07), the API twin 678,698 to 671,457 (-7,241), receive 3,195
unchanged, the client case 184,183 to 184,297 (+114). Two reds:

1. `object_slot::tests::the_arena_a_listening_session_opens_by_row_measured` read a listener's
   rows by `ArenaPlan::rows`, which a plan lists only where the build lays its plans out at the
   open (`runtime-plan`) or in wz-capi-coop's own tests. A `peer` build no longer names
   `runtime-plan`, so the test did not compile under `-default,os-host,peer,...`. It now reads
   the build's regions, the arena a region-only build opens by: it moved to
   `session::preset_region_tests` (`PRESET_REGIONS` is private to `session`) under the same name, so the
   commands that run it by name (`base-rss.md` M4, `win-budget/rss.md` R5) still find it. For
   each shape it prints the shape, its tables' layers under the opening limits, the bytes those
   tables take and the bytes the region reserves; row by row only where a list is kept (a build
   with `config-policy` or `config-limits`, which names `runtime-plan`); then a listener's open
   against its region's bytes. A region-only build has no list of rows to print: R5's page map by
   row reads a build with `config-limits` added, whose rows are laid out by the same walk (under
   `PICO_PRESET`, that build's opening limits, and not the preset's bound).
2. The client case grew by O2's text. O2 (`e38eaa9c10`) answered a verdict from the door's check
   (`Kept`: a comparison of the kept text with the written one at each check, folded over every
   endpoint, the stated and the scouted), carried the reading it chose in `OpenRequest`, and linked
   `open_source::as_written` beside `engine_text`: +189 on a client, which the region steps' -75
   did not cover. The verdict is taken out; what stays of O2 is `kept_text`'s answer of a text
   with no config and no metadata where it lies, so neither the check nor the engine's reading
   copies a plain text into a row of the stack. The engine reads each endpoint again by
   `engine_text`, as before O2, whose first steps (the scheme's keys and the scan of the text) are
   the part of the reading a plain text still costs. Reading the endpoint once is O3's: the
   config reader converts it once into the form the dial takes, and the engine's reading, the
   verdict and the reading's slot in `OpenEndpoints` all go with it, where a verdict here only
   chose between two readings at a cost in text.

Expected, not measured: the client case at about the base's 184,183 less 40 (the package's +114,
less O2's +189, plus the fast path's 30 to 40 bytes that stay), so no preset case grows; the API
twin loses O2's verdict too (about -150 more). Open Ir rises from 53,548 by the engine's second
reading of the one endpoint without its copy, about +250 (W/P about 1.075); the receive does not
move. One candidate is left on the client: a region-only build's set of regions holds a `Result`
for each shape, which the build's own assertion proves is `Ok`, so the open tests a refusal no
such build can hold (about ten bytes). Proving it by type needs a set of laid-out regions of its
own type: a second `RegionSet` impl over `[ShapeRegion; N]` beside the one over any
`AsRef<[Result<ShapeRegion, ArenaRefused>]>` is refused by coherence (an upstream impl of
`AsRef` for arrays could make them overlap).

**Main's integration run mv4 and its three gate reds.** Three static gates refused the merged
package; each is repaired at its cause, nothing raised and nothing silenced.

1. `limit_read_gate.py`: the region shapes (`dial_role_shape`, `listener_shape`) and
   `kept_text` read the build's `MAX_STATIC_CONNECT` and `MAX_LOCATOR_LEN`, and `preset_over`,
   which the gate listed, no longer did. The shapes run only when the build is compiled, laying
   out the rows of a region, so their read is the build's storage sizing: it is now one constant,
   `session::REGION_DIALS`, listed with that reason, and `preset_over`'s row is gone.
   `kept_text` runs at every open; a plain text is held to the room of the row it would be kept
   in (`kept.capacity()`, the same number), so the check reads the storage it guards and not
   the build's limit.
2. `feature_public_surface_census.py`: `PlanShape::over_udp` (`udp-listen`) and
   `PlanShape::joining` (`group`) are public items of wz-capi-coop with no row; its
   `OFF_AXIS` row names both, with the pico builds that lay them out and the `tests::arena`
   tests that hold them. `tables-on-use` gates no public item any more and its name is deleted.
3. `upstream_citation_anchor_gate.py`: two zenoh-pico citations were bare (128 against 126): the
   interest answer's in `wz-session-core/src/pubsub.rs`, whose needle wrapped across a comment
   line, and section 12 of `feat-adv.md`. Each is written as path and needle on one line.

Expected, not measured: no byte and no Ir moves. `REGION_DIALS` is the same constant folded into
the same compile-time regions, and `LocatorText::capacity` is its const generic, which the
comparison folds to the number it read before.
