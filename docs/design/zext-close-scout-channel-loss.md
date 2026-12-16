# zext: six mechanisms at the edges of a session's life and its send and receive paths

Six problems a program meets at the edges of a session's life and of its receive and send
paths, each fixed here by one general mechanism of wz's, in wz's own words, beside the upstream
surface it extends. Every mechanism is opt-in: a program that does not ask for it gets the
behaviour of the preset it builds (zenoh-pico's for the pico preset, zenoh-c's for the c preset),
and a preset's defaults do not move.

Each section has four parts: the problem in one sentence; the mechanism wz gives; what a product
built on wz keeps for itself (its own names, arguments and configuration, which live in that
product's repository on top of the mechanism, never here); and how the claim that the mechanism
does the job better is measured. Nothing here says "better" before the measurement it names.

## 1. A close that can be finished

**The problem.** A program that ends a session needs to know that the session gave back
everything it held, or else to be able to finish the ending later; and it must not lose answers
it is still waiting for because it closed too early.

**Upstream.** `Session::close` (`zenoh/src/api/session.rs` @ `pub fn close(&self) -> CloseBuilder<Self> {`)
takes the session's primitives out, drops every queryable, subscriber and pending query with
them (`zenoh/src/api/session.rs` @ `let _queries = std::mem::take(&mut state.queries);`) and
sends the close; a second close finds no primitives and returns. Nothing in it can fail half way,
and it never refuses: a get still waiting ends with the close. zenoh-pico's `z_close` is the same
shape. Neither close retracts a key the program declared (`z_declare_keyexpr`): zenoh's takes
its table of them out with the primitives the one sender of a key's retraction needs
(`zenoh/src/api/session.rs` @ `let _local_resources = std::mem::take(&mut state.local_resources);`,
`zenoh/src/api/session.rs` @ `pub(crate) fn undeclare_prefix(&self, expr_id: ExprId) -> ZResult<()> {`),
and zenoh-pico frees its table and sends nothing (`vendor/zenoh-pico/src/session/resource.c` @
`_z_resource_slist_free(&zn->_local_resources);`), a key undeclared after it finding no open
session to send on (`vendor/zenoh-pico/src/session/keyexpr.c` @
`_z_session_weak_upgrade_if_open(&declaration->_session);`). So `zext_close` retracts the
entities it is handed and no key: the keys go with the session's links, as upstream's do. wz's `z_close` cannot fail either (`crates/wz-capi-pico/src/session.rs` @
`handle.drive.close();`). wz's `zext_close` undeclares the entities a program hands it, the last
first, then closes; every step is made, and the answer is the first step that failed
(`crates/wz-capi-pico/src/open_declared.rs` @ `let closed = z_close(session, options.cast());`): a
failed undeclare still closes the session, so the program learns of the failure only after it can
no longer act on it.

**The mechanism.** Two members appended to `zext_close_options_t` (SIZED STRUCTS: a program
compiled before them states neither and keeps today's behaviour):

- `on_failure`: `ZEXT_CLOSE_CONTINUE` (0, today's) or `ZEXT_CLOSE_KEEP_OPEN`. With
  `KEEP_OPEN`, the first undeclare that fails stops the close: the entities undone before it are
  left null, and so is the failed one, since an undeclare lets its entity go whatever it answers
  (as zenoh-pico's does, and as wz's door does: `crates/wz-capi-pico/src/abi.rs` @
  `core::ptr::write_bytes(obj, 0, usize::from(facts.size));`); the elements before it in the
  array stay declared, the session stays open and serves them, and the answer is the failed
  step's code. Calling `zext_close` again with the same array resumes where it stopped, because
  an entity already undone is null and is passed over. No state is added to the session: the
  array the program holds records how far the close went. An undeclare fails only for an entity
  whose session is gone or that the session no longer holds, so what the stop protects is the
  rest of the array and the session, not the failed entity.
- `pending`: `ZEXT_CLOSE_PENDING_END` (0, today's and upstream's: the close ends what is pending)
  or `ZEXT_CLOSE_PENDING_REFUSE`. With `REFUSE`, a session that still has a get or a liveliness
  get waiting for its final, or a query the program holds and has not ended, is not touched: no
  entity is undeclared, nothing is closed, and the answer is a new code
  `ZEXT_ERR_CLOSE_PENDING` (-23). It is read twice: before the first undeclare, so the common
  refusal undoes nothing; and as the close begins, under the session's lock where every get
  begins, the session marked closing in that same hold
  (`crates/wz-capi-coop/src/engine.rs` @
  `if !guard.0.engine.released && self.owes_the_program(&guard.0) {`), so a get asked
  after it is refused as on a closed session and none is ended by the close. A get another thread
  begins between the two readings finds the undeclarations made and the session open: the
  array records them, and a later call closes. A query's row is read under its plane's hold
  inside the session's; a Request that arrives from a peer after the reading is ended by the
  close as every query is.

**A close that waits for the session's threads under a deadline.** `KEEP_OPEN` leaves a session
that failed to close in use, and every way above waits for the session's threads and callbacks for as
long as they take. `ZEXT_CLOSE_STAY_CLOSING` (`session-state`) marks the session closing before its
first step and leaves it so where a step fails or something is still owed, for a later call to
close. Its `timeout_ms` (`close-keep-closing`, on `session-state`) adds a deadline to that close:
0, the value of a program sized before the member, is the close that waits as `z_close` does. Two
members more are read with it: `timeout_ms`, and a value of `pending`,
`ZEXT_CLOSE_PENDING_REFUSE_KEPT`, which refuses the close while the program keeps a query and lets
it end the gets still waiting. Either with another `on_failure`, and the second with a `timeout_ms`
of 0, is `Z_EINVAL`, so what the other ways do is untouched. A build with `session-state` and
without `close-keep-closing` answers both `ZEXT_ERR_UNSUPPORTED`, nothing undeclared or closed.

The order, each stage's failure leaving the session at the stage
(`crates/wz-capi-coop/src/engine/held_close.rs` @ `pub fn hold_close(`):

1. The questions that refuse the close with nothing done: a call from a callback of the session's
   own, or from the thread that drives it, is `ZEXT_ERR_BUSY`, since the close would wait for its
   own caller; so is a call while another thread's call of the same close is under way, and it
   waits for none.
2. The session is marked closing as `ZEXT_CLOSE_STAY_CLOSING` marks it, under the hold where every
   get begins, and on the call that finds no deadline set, what `pending` refuses is
   `ZEXT_ERR_CLOSE_PENDING`, the session left closing with its threads running, as the close
   without a deadline leaves it at what is still owed. Otherwise that call sets the close's one
   deadline, `timeout_ms` on from now on the session's clock (`ZEXT_CLOSE_WAIT_FOREVER` for none),
   and ends the session's runs; a later call finds it set and moves it not. From the mark a write,
   a get and a declaration are refused as on a closed session, each door answering its own code
   for one; from the deadline a keep of a query and an arm or a start of a reader are too. The
   deadline lies in a word of its own beside the session's closing mark, so the arms and the keep
   read it with no take of the session's lock.
3. The session's threads are told to end, and the call waits until the deadline for them, for the
   callbacks in flight on any thread and for a start under way on another thread; a callback begun
   before the threads end still runs, and a query kept before is still answered. Past the deadline
   the answer is `ZEXT_ERR_SESSION_CLOSING` (-13). It is not `ZEXT_ERR_CLOSE_PENDING`, which says
   that something the program asked for is still owed.
4. The entities are undeclared, the last first, which sends their undeclarations behind what the
   session still staged; the first that fails is the answer, and the session stays closing.
5. The session is closed as `z_close` closes it.

A later call with the same array asks stage 1 again and goes on from where the session is; one made
after the deadline looks once and waits for nothing. The deadline bounds the wait of stage 3, the
only one a program's own code can hold without end. It does not bound the sends of stages 4 and 5,
which wait as any send does, for as long as the session's queue settings let a blocking message wait
on a link that takes nothing.

**The product's part.** A product whose own close is a state machine (a closing state that
refuses its data plane, a generation counter, a busy answer while its own executors run) maps
it onto these two members and its own bookkeeping; its state names, codes and the order of its
own drains stay in its repository.

**Measured by.**
- A named test per member: with `KEEP_OPEN` and an undeclare made to fail, the session still
  delivers to an entity left declared, and a second `zext_close` closes it; each entity's
  undeclaration is sent on the wire exactly once over the two calls (counted at the peer). With
  `PENDING_REFUSE` and a get waiting, the close answers `ZEXT_ERR_CLOSE_PENDING`, the get's reply
  still arrives, and a close after the final succeeds.
- What the program must track to resume a close: nothing beyond the array it already holds
  (counted: no new handle, no new state value).
- The bytes the close path grows by, read from the size ledger of the pico build with the
  capability on and off.

## 2. Scouting in memory the program lends

**The problem.** A program that discovers its peers only at its start wants the memory that
discovery took back for the rest of its life, while its sessions keep running.

**Upstream.** zenoh-pico's scout keeps its window in its caller's frame and its Hellos on the
heap (`vendor/zenoh-pico/src/session/scout.c` @ `_z_scout_t scout;`). wz keeps no heap: a scout's
table of Hellos and the buffer it reads each datagram into are the library's static memory,
claimed by one window at a time (`crates/wz-capi-pico/src/scout.rs` @
`static TABLE: Region = Region(UnsafeCell::new(HelloTable::new()));`), 10,840 B on the default
limits (`docs/design/scouting-one-window.md`, 3.3). That memory is never the program's: a static
image that scouts once carries it for its whole life.

**The mechanism.** The window runs over a table and a buffer it is lent for one scout, and the
static table and buffer are removed: lent memory is the only way a scout gets its memory, so no
image carries the scout's memory past a scout. A new door lets the program lend it, behind a new
capability, `scout-storage` (Kconfig `WZ_CAP_SCOUT_STORAGE`, header macro
`ZEXT_FEATURE_SCOUT_STORAGE`), off by default and in every preset:

```c
z_result_t zext_scout_storage_size(const z_loaned_config_t *config, size_t *out);
z_result_t zext_scout_in(z_moved_config_t *config, z_moved_closure_hello_t *callback,
                         const z_scout_options_t *options, void *storage, size_t len);
```

`zext_scout_in` is `z_scout` with the window's table and buffer laid in `storage` (16-byte
aligned, at least what `zext_scout_storage_size` answers for that config's limits): when it
returns, nothing of the scout is held and the storage is the program's again. `z_scout` keeps its
signature and lends the same window storage from its own frame, for the call alone
(`crates/wz-capi-pico/src/scout.rs` @ `struct WindowFrame(`), a frame the stack-bound rows then
carry. It takes none from the heap where zenoh-pico keeps its Hellos: the C library's no-heap
contract holds a scout a program asks beside its sessions to no allocation (the `scout` round of
`crates/wz-capi-pico/tests/no_heap_after_open.rs`), and the library has no form with a heap
beside it. The claim that let one window at a time hold the
static table goes with it: two scouts on two threads hold two storages and do not wait for each
other, and a scout asked from a scout's callback is no longer refused for want of the table.

**The product's part.** A product that hands discovery a memory block from its own memory plan
and later asks for it back lends that block to `zext_scout_in` for each scout; its "give back"
step is then a check that no scout of its own runs, and its pool layout stays in its repository.

**Measured by.**
- A named test: a scout through `zext_scout_in` finds the same Hellos as `z_scout` on the same
  peers, writes nothing outside `storage`, and holds nothing after it returns (the storage
  zeroed by the test and scouted again gives the same result; a second scout on another thread
  with its own storage does not wait).
- The image's `.bss` before and after, read from the size ledger's rows of the pico and MCU
  builds (the static window is 10,840 B on the default limits today); the frame `z_scout` takes,
  read from the stack-bound rows. Neither number is stated before the
  rows are read.

## 3. A byte bound on a channel

**The problem.** A program that receives over several links wants the work of each link handed
to a worker of its choosing, so that a slow handler of one link does not delay another, and wants
the bytes waiting for those workers bounded, so that a fast sender cannot take all its memory.

**Upstream.** A channel is bounded by a count of elements (`FifoChannel::new(capacity)`,
`zenoh/src/api/handlers/fifo.rs` @ `pub fn new(capacity: usize) -> Self {`; the ring's,
`zenoh/src/api/handlers/ring.rs` @ `pub struct RingChannel {`), never by bytes. wz's placed
channels are bounded the same way (`crates/wz-capi-core/include/zext/memory.h` @
`size_t capacity;          /* elements held at once, at least 1; 256 */`). The link a sample
arrived on is already readable (`zext_sample_get_link_peer`), so a callback can hand each sample
to the channel of its link; what is missing is the bound in bytes.

**The mechanism.** One member appended to `zext_channel_options_t`: `max_bytes`, the payload
bytes the channel holds at once (0, the default, is no bound in bytes). A sample, query or reply
whose payload would take the held bytes past it is handled as `full` says (refused, or the oldest
dropped until it fits); a single element larger than `max_bytes` is refused and counted. Two
members appended to `zext_channel_counts_t`: `held_bytes` and `most_held_bytes`. A program
that wants a worker per link makes a channel per link, each with its own bound, and routes in its
callback by `zext_sample_get_link_peer`; the session's read task never waits for a worker
(the fifo refuses rather than blocks, `docs/design/zext-channels-in-program-memory.md`, 1).

**The product's part.** A product that declares its receive dispatch as a setting of its memory
plan (one dispatcher per link group, a pending-bytes limit) builds that setting from per-link
channels with `max_bytes` and its own routing table; its names and limits stay in its repository.

**Measured by.**
- A named test: payloads of known sizes into a channel with `max_bytes` set; `held_bytes`
  never passes it, the refusal or the drop happens at the first element that would, and the
  counts say so; `max_bytes` 0 behaves as today (the existing channel tests unchanged).
- Threads the receive path needs: the program's workers only, no thread of the library's per
  link; copies of a sample's payload between the wire and the worker: counted in the test.

## 4. Messages lost before the wire, per link life, and links lost

**The problem.** A program wants to know how many of the messages it handed the session were
dropped on its own side before reaching the wire (a write that failed, a batch that could not be
sent), for every link the session sends on, group links included, and to tell the count of a link
that came back from the count of the link it replaced; and how many links the session lost since
it started, including those lost before it was listening.

**Upstream.** zenoh counts network messages dropped for congestion per transport and per link
(`commons/zenoh-stats/src/stats.rs` @ `incr_counters("tx_n_dropped", count);`), behind its stats
feature, and never resets them. The advanced publisher's miss detection
(`zenoh-ext/src/advanced_publisher.rs` @ `pub fn sample_miss_detection(mut self, config: MissDetectionConfig) -> Self {`)
finds a loss at the receiver, after the fact, by sequence number. wz counts frames a link did not
write (`crates/wz-session-core/src/transport_tx.rs` @ `pub fn lost_frames(&self) -> u64 {`), kept
across a reconnect, read for unicast links only: a group's member reads
`ZEXT_LINK_LOST_FRAMES_UNREAD` (`crates/wz-capi-core/include/zext/links.h` @
`/* lost_frames of a link whose count the session could not read: a group's`).

**The mechanism.** One member appended to `zext_link_facts_t` and six to
`zext_session_links_t`:

- `messages_lost_this_life` (both): the network messages the session accepted for the link and
  did not put on the wire during the link's current life, for any cause on its own side: a frame
  the link did not write counts every message it held, a batch the send place gave up counts every
  message in it, a message dropped for want of room before it entered a frame counts one, and a
  message sent in fragments counts once, at the first of its fragments lost. The summary sums it
  over every link the session sends on, its groups' links included, saturating. `lost_frames`
  keeps its meaning, so a program compiled before either member reads what it read.
- `framed_data_lost_this_life` (summary only): the part of that loss a program cannot read off its
  own writes. A message dropped for want of room was refused by the queue settings the program
  chose, and a declaration is none of its data; what is left is data the session had taken into a
  frame and the link then did not carry: each data message of a batch given up, and the one message
  of a chain of fragments once any of them was lost, or once the chain was cut with some of it gone.
  A chain a sender that waits for nothing cut is not counted: its message is still that sender's. The
  send place tells the two counts apart (`crates/wz-session-core/src/send_place.rs` @
  `pub struct LostMessages {`), by whether the message was a control message when it was handed
  over, since a build or a link of one conduit frames data and control messages together.
- `links_lost` (summary only): the unicast links of the session that went since it opened, each
  departure counted (a link that comes back and goes again counts again), saturating. Its scope is
  the session's, not a link's: no link's life resets it. It is counted where the engine records a
  departure, whether or not a listener is declared, so a link lost before the program declared
  its listener is counted too.
  It is an operating observation, not a test's verdict: a test judges link lives by a harness
  that causes them and watches them, and a product that wants a count from its own start
  subtracts the value it read then.
- `declared_links_lost` (summary only): of those, the links whose peer the session had begun to
  tell its declarations. A link that went between the end of its handshake and that first telling
  carried nothing of the session's, and a program that counts the peers it lost does not want it.
  The engine marks the link where a turn of its declarations is written, a turn with nothing to
  write included (`crates/wz-capi-coop/src/engine/standing.rs` @
  `pub(super) fn declare_to(&mut self) {`), and reads the mark where the departure is counted. It
  saturates in 32 bits, where every value is a count, so whether it was read is said beside it
  (`loss_detail_result`) and not by a mark among the counts.

`framed_data_lost_this_life` and `declared_links_lost` are the detail of a loss, kept by their own
capability, `link-loss-detail` (Kconfig `WZ_CAP_LINK_LOSS_DETAIL`), off by default: keeping them has
the send place read whether each message it writes is a control message, each link keep a word
more and each face a mark of its first telling, which a program that reads only what it lost does
not pay for. `loss_detail_result` says whether both were read: `Z_OK`, or `ZEXT_ERR_UNSUPPORTED` in
a build without the capability, which leaves both 0.

A link's life is the time from its placing to its departure. On the cooperative engine every link
the session dials or accepts gets its own transmit half when it is placed, so a link that comes
back starts at 0 and is told to the program as a new link (its link event); on the tokio engine a
reconnect places the next link under the same half, and the count is zeroed where it is placed.
A program that reads the summary alone sees `links_lost` move whenever a life ends, which is
what tells it that a link's count started again; no life number is added.

The name says what differs from upstream's `tx_n_dropped`, which counts messages dropped for
congestion over the transport's whole life: these are messages, of the link's current life, lost
for any cause on the session's own side. A group's member reports its group's link: the count of
the link that sends the group's frames, and the summary counts that link once however many
members it has. Upstream counts no lost link: its link events listener
(`zenoh/src/api/info.rs` @ `pub fn link_events_listener(&self) -> LinkEventsListenerBuilder<'_, DefaultHandler> {`,
unstable) tells each link that goes to a listener declared before it went, and keeps no count; so
does wz's (`zext_declare_link_events_listener`), which also takes a listener place.

**The product's part.** A product that reports a single number of lost messages for its whole
application reads the summary's `messages_lost_this_life`, and one that reports the links it lost reads
`links_lost`; the names of its calls and its error codes stay in
its repository.

**Measured by.**
- A named test per rule: a frame of n messages dropped by the link's writer moves
  `messages_lost_this_life` by n and `lost_frames` by 1; a chain of fragments lost whole moves it
  by 1; a batch of declarations and data given up moves `framed_data_lost_this_life` by its data
  alone, a message dropped for want of room by none; a link placed again restarts it; a link that goes moves `links_lost` by 1 with no
  listener declared, and again when it comes back and goes again; a frame dropped on a group's link is counted in the summary once; a
  program's struct that ends before the new members is written no further than it did.
- What reading the counts costs: one walk of the session's links under the lock the walk already
  takes, no lock per link, against a design that pins each transport to read it.

## 5. A start in two steps

**The problem.** A program wants everything a session needs fixed, and every watch it keeps
armed, before any socket opens, so that nothing that arrives as a link comes up is missed and a
start that cannot get its memory fails before it touches the network.

**Upstream.** An open is one step: `zenoh::open` (`zenoh/src/api/session.rs` @
`pub fn open<TryIntoConfig>(config: TryIntoConfig) -> OpenBuilder<TryIntoConfig>`) makes the
session and starts its links together, and zenoh-pico's `z_open` does the same. A subscriber
declared after the open misses what its peer sent while the program was declaring it. wz's
`zext_open` declares the entities of an array before any link opens
(`crates/wz-capi-core/include/zext/session.h` @ `/* What zext_open adds to z_open, sized by the program:`),
but only the kinds that array names (subscribers, queryables, publishers, tokens): a link events
listener, a liveliness subscriber or a matching listener cannot be armed before the links open.

**The mechanism.** One member appended to `zext_open_options_t`: `start`,
`ZEXT_OPEN_START_NOW` (0, today's) or `ZEXT_OPEN_START_LATER`. With `LATER`, `zext_open` makes
the session, takes its memory and declares its array, and opens no link and no socket: the
session is prepared. Every declare function works on a prepared session as on an open one,
listeners and watches included; nothing is sent, a put reaches no one, a get ends at once with
its final. A new door starts it:

```c
z_result_t zext_session_start(const z_loaned_session_t *session);
```

which opens the session's links as `z_open` would have, each link's first telling of the
session's declarations carrying all of them, and then starts the read task the open's options
asked for. A second start, or a start of a session not prepared, is `Z_EINVAL` and changes
nothing; a close of a prepared session closes it with nothing sent. A program that never asks for
`LATER` has the one step it has now.

No reader of the session runs before its links are opened: until the start returns, the start of
the library's read task (`zp_start_read_task`) and the run of a task the program armed
(`zext_session_task_run`) are refused with `ZEXT_ERR_SESSION_NOT_STARTED` (-24), the armed task
staying armed for its run after the start. The engine keeps this in the one byte that already
says what a session's links wait for (`links_held`, `docs/design/link-activation.md`): the
start takes it by compare and swap, so a second start and a reader asked meanwhile find it taken.
Under `link-activation` `at-first-run` the start hands the links on to the task's first run
instead of opening them. `zext_open_options_t` gains `start` and a reserved word after its three
words, so a program compiled before them has the one step.

**The product's part.** A product whose own start fixes a memory plan and its geometry first,
then arms its arrival watches, then opens, maps the first step onto `zext_open` with `LATER` and
its own declarations, and the second onto `zext_session_start`; its plan's validation and names
stay in its repository.

**Measured by.**
- A named test: a link events listener and a subscriber declared between `zext_open` with
  `LATER` and `zext_session_start` are told the first link's arrival and receive the first sample
  the peer sends as the link comes up; no byte leaves the session before the start (counted at
  the socket); a start refused for want of memory or a refused declaration has opened no socket.
- What arrives unseen between the open and the last declaration: nothing, by the order the doors
  impose, against what one-step open loses in that interval (counted in the test with the
  one-step open as the control).

## 6. Steps

| step | what | where |
|---|---|---|
| 1 | this note | `docs/design` |
| 2 | messages lost before the wire, links lost (section 4) | `wz-session-core` (the count), `wz-capi-pico` and `wz-capi-core` (the facts, the header), the ABI register |
| 3 | a close that can be finished (section 1) | `wz-capi-pico` (`zext_close`, the code), `wz-capi-core` (the header), the ABI register |
| 4 | a byte bound on a channel (section 3) | `wz-capi-pico` (the channels), `wz-capi-core` (the header), the ABI register |
| 5 | scouting in lent memory (section 2) | `wz-session-core` (the window over lent parts), `wz-capi-pico` (the door, the static window removed), the capability, the ABI register |
| 6 | a start in two steps (section 5) | `wz-capi-coop` (the prepared session), `wz-capi-pico` (`zext_open`, the door), `wz-capi-core` (the header), the ABI register |

Each step lands with its named tests, each of which turns red when its rule's line is undone.
