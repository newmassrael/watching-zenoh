# The put and the receive of one small message

What one put of 8 bytes and one delivery of it cost the CPU, and the structure that makes both
cheaper than the twin they are compared with. The figures are callgrind instructions per message
of the pthread build, 144 puts a batch, one link, one subscriber; they count what a message runs,
not the socket.

| | twin | wz, pin of 12-09 | wz, main (walked in the code) |
|---|---|---|---|
| put | 1,329 | 3,005 + 232 for its static payload | about 2,300 |
| receive | 561 | 2,697 | about 2,640 |

Main's put no longer takes the session (`put_prepared`): the session's lock, its verdicts, the
decision and the key's copies, about 720, are gone. Its receive is the pin's but for the let-go's
memo of its inputs.

## The idea

Between two messages of one stream nothing changes but the payload, and wz derives everything
again for each. The twin does not: it keeps the bytes before the payload and the place they go to.
So wz keeps them too, on both sides, as an exact-match cache in front of the general path (an
inline cache, as a compiler's call site keeps the last receiver it met): a hit compares once and
does the message's own work; a miss runs the general path, unchanged, which fills the cache. One
general body stays; nothing is decided twice, because what the cache holds is what that body
decided, and what it stands on moves an epoch the hit reads.

## Put

| step | what | saves | put after |
|---|---|---|---|
| P1 | a payload no deleter releases holds no block: its own words say its bytes stand, so none is taken or given back, and its clone reads on where they lie | 350 | 1,950 |
| P2 | a prepared put whose faces each hold a frame open in the caller's window is appended to it: head, payload length, payload, under the conduit's lock, before a room, a deadline or a frame is thought of; in each form whose faces are sent after the take, each face's own place (`face-send-places`) or the session's send lock of the zenoh-pico preset, by one step on each face (`Session::joined_window`) | 890 | 1,060 |
| P3 | the prepared put is asked for first, before the put's way, answer and passes are laid out; in the form of each face's own place, and under the send lock where the build names `window-joins` | 150 | 910 |
| P5 | outside a window: the frame's header and the head written into the slot in one walk (`push_whole` with the head), no encoder called through a pointer | 450 of an unbatched put's 2,780 | |
| P6 | outside a window, on a link at rest, in the form of each face's own place over links that lend their one ring record (the C library's with `face-send-places`): one step asks the link's room, writes the frame from the head into what the link lends and commits it (`SessionLinkActions::push_in_one_step`) | 1,386 of an unbatched put's 3,354: it takes 1,968 where zenoh-pico takes 2,548, and a put of the batch window to one face 1,183 where zenoh-pico takes 1,820 (callgrind, the release library's profile) | |

P2 is safe because an open frame is the general path's own answer to every question it skips: the
link was up, the limits settled, the room there. What can move since, the send gate, a congestion
close, declarations owed to the face, a blocking sender waiting for the face's room, deferred
sends and a Control frame left open, is read (one load each). A frame that cannot take the message
whole leaves it to the general path. Under the send lock a face still owed declarations is not
joined at all: the general path writes them first.

P6 is safe because a conduit at rest leaves the general path one thing to do. Nothing is written,
claimed or kept there, no window is open, and the link has room now, so the message is the next
frame whole. What P2 reads is read here too, and a frame that is refused its room, or does not fit,
gives the record back and takes no number, so the general path that follows finds the conduit as it
was and waits, drops or cuts the message as it does any.

## Receive

| step | what | saves | receive after |
|---|---|---|---|
| R1 | a link's reader keeps the last four Pushes it handed on: the bytes of each up to its payload's length (`RepeatedPush`), the row it reached, and the count of the rows' moves (`Session::rows_moves`); a record that begins with one's bytes at that count is that row's | 1,600 | 1,050 |
| R2 | a run: the call on the row is begun once for the records that hit one after another, so the session's lock, the pin and the let-go are the run's and not the message's; an undeclaration moves the count and waits for the call as it does now, so it waits for one callback at most | 550 | 500 |

The two are one piece of code (`engine/push/repeats.rs`, the cfg `wz_push_runs`): the walk of a frame's
records asks its host what it knows of the bytes it stands at before it reads a record
(`walk_lent_repeats`, `RepeatSink::take_repeats`), so a hit runs none of the reader; a walk its
host may not hand itself is read through by the same loop, which then asks nothing, so the host's
records have one reader. The Pushes of one publisher that follow each other in a frame are handed in
one delivery of the thread's (`Session::hand_stretch`): the Push they repeat on the frame, the row,
the sample and the receive buffer are found once for them all, and the callback is handed them in
one call of its own (`SampleCallback::hand_each`). What another thread or the callback may change,
the session's end, the rows' moves, a link that joined and a let-go deferred, each moves one count
(`Session::runs_cut`), and a run asks that count alone between two Pushes: a move ends it before
its next Push, and the next run asks what it stands on again. A let-go owed as a run begins makes
it a run of one. The room the link owes
answers in is asked by the walk, before the first of them and after the last, as no Push takes it. A
Push a run keeps is pinned and called by the one body every Push's hand goes through
(`Session::pin_and_call`).
Built where the build names `push-runs`
and a read task beside the program's calls reads a host's faces with the session's lock let go of,
each with a send place of its own or all under the session's send lock. A read team's build is one:
it hands every Push with nothing of the session held, over the left-right lists of the rows
(`PublishedRows`), so the count its runs stand on is of the changes written to those lists, and a
run's call is begun in a list the read holds in place of the session.

Kept is a Put that says nothing but its key, its QoS and its payload, on a key its peer names, that
reached exactly one subscriber; nothing is kept while an interceptor, a sample's judge or the
node's clock has a say in each sample. What a Push kept stands on, and what forgets it:

| stands on | moves as | forgotten by |
|---|---|---|
| the key its id names | the peer declares or undeclares it | each record of the link that is no Push |
| the face, its link and class | the link comes up or goes | each event of the link |
| the peer naming its keys over one link | a second link joins the face | the face's count of the links that joined, read before each run, a join cutting the run in flight; none is handed as a run while one stands joined |
| the row the key reaches | a subscriber's row is written, or about to go | the tables' count, told with the session held; in a read team's build, the lists' |
| the key gate admitting all | a gate replaces it | the same count |
| the session standing open | it closes | read before each run, the close cutting the run in flight |

The runs stand beside the plans below, neither in the other's place: a run answers a Push by the
bytes before its payload and reads no record, and a plan answers one whose key a run does not know.

A frame whose records hit none of the four learns at most four of them and reads the rest through.

### The delivery plan of a key a peer declared

Where the build carries the receive key plans (`rx-key-plans`, off by default), past the four
Pushes a reader keeps, a Push on a key its peer declared and names by its id alone is handed to the
rows its key's delivery plan names, with no row matched: the session's tables are
split into a control plane, which writes the rows, and a data plane, which reads what the rows
compiled to for the key (RFC 3746, the ForCES framework: the RIB decides and the FIB it compiles
forwards).

| part | what it is | where |
|---|---|---|
| the plan | the rows of the one table of entities whose patterns meet the key, a bit for each place (`PlannedRows`), and the count of moves they were compiled under | the row of the peer's alias of the key (`id_map::AliasRow`, `KeyPlan`), found by the scan that finds the key |
| the count of moves | moved by every row written (`SubscriberPlace::write_listener`) and every row undeclared (`SessionTables::undeclare_listener`); a key gate replaced moves nothing, as a plan holds nothing of the gate | the session's tables (`plan_epoch`) |
| what a message read | the plan's rows and the count, a value the message carries across the pins of its walk (`Planned`) | the lend that resolved the key (`LocalSubscribers::read_plan`) |

A declaration writes no plan: it moves the count, and a plan compiled under another count is
compiled again as it is next read, so a move costs one compile for each key read after it, and a
message where nothing moved compiles nothing. A walk let go between its pins compiles again at the
pin after a move, from the row it stopped at. The key gate is asked of each message, once, at its
first pin, and whether a row named hears the message (its locality and the links it is limited to)
is read off the row as it is taken: one plan answers a message from any face. Once in `u32::MAX`
moves the count comes to its last value, where no plan is current; before it reads a plan again,
the holder of the faces walks every face's aliases once, forgetting each plan
(`PeerTables::forget_plans`), and the count starts again at 1 (`SessionTables::turn_plans`), so
no plan compiled before the turn is read under a count the turn hands out again.

A plan lies where a message names a key by an alias, and nowhere else: its memory is spent on the
keys that are named that way, and it comes and goes with its alias. A key two peers declare has a
plan in each alias's row, each compiled on its own and again on its own after a move: two plans and
two compiles where one key row shared by the aliases would hold one, the price of keeping no row
for keys no alias names. The static policy, whose alias rows hold their keys' whole buffers inline,
keeps no plan (`Storage::PlanPresence`), and its peers' messages walk the rows. A message that
names its key by its text, the session's own put, a token and a query walk the rows, each row's
pattern matched against the key, and compile no plan.

A build without `rx-key-plans` keeps no plan under any policy (`bounded::KeyPlans` is `Absent`):
the plan's field of an alias row, the count of moves and its turn take no byte, the reading and
forgetting of plans compile to nothing, and every message walks the rows by the one body a build
with plans walks a key no alias names by (`SessionTables::walk_rows`, `WalkRows::Matched`). The
plans buy time per message at a cost in code, so no image that holds its size against zenoh-pico
carries them, and the profiles that measure time turn them on.

## Size

The caches are host forms': the MCU images must not grow, which each step's reading of the three
images (`size_verdict`) says. P1 is the common code's and is weighed there. P6 is no capability: it
is the step of the one body every put takes (`SessionLinkActions::send_put`, `wz_rest_puts`) in a
build whose links each lend their one ring record. P2, R1 and R2 are each a capability of their
own, off in the zenoh-pico preset and on in the host's performance profiles (`host-peer-all`): P2
is `window-joins` (`wz_window_joins`), R1 and R2 are `push-runs` (`wz_push_runs`), so an image
that names none links none of their bodies, whatever form its sends take. P3 is the form's whose faces each keep a place to send under, and the send lock's
with `window-joins`: its early answer is a second way out of the put's body. The receive's plans
are every form's but the static policy's, in a build that carries them: their code is beside the
matcher's walk, which every message that names no plan still takes, and their memory is the
plans' table above. The images held against zenoh-pico are built without them and pay neither.

## What is left

- The static policy walks the rows for every Push (`Storage::PlanPresence` is `Absent` there).
  Once the MCU receive cell is measured against zenoh-pico, a loss there is answered by a plan
  designed for the static policy, one that does not keep a second key buffer.
- The entry and exit of a message stay in line; every other site's find, handle and let-go goes to
  one body each, and an operation finds its row once (`docs/design/d6-one-lock.md` 14.3).
- The plans are read in place, one copy, under the session's hold; the two copies for readers
  apart from the control plane are not built yet.

## What is not this document's

The record's decoder (`docs/design/receive-one-reader.md`) and the get's send
(`op-cost-declare-get-open.md`). The steps of that document's put section that P2 and P5 carry
out are its 8, 21 and 22.
