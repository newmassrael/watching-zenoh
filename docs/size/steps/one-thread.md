# A build of one thread

The register's steps `OT-1` to `OT-3` (`deploy/size-steps/register`), the publish and declare cells of the library
built with `WZ_CAP_MULTI_THREAD` off, against zenoh-pico built with `Z_FEATURE_MULTI_THREAD` 0.

## 1. The promise

The library's calls come from one thread at a time. Zenoh-pico states the same of its build: each of its mutex calls is
nothing there (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
`static inline z_result_t _z_transport_tx_mutex_lock(`), so it runs no locked instruction for a message.

wz adds one door zenoh-pico does not have: a program that carries its own transport hands in what arrived
(`zext_transport_received` and its siblings) from a thread of its own, beside the library's calls. So a word belongs
to one of two sets.

| who reaches it | words | in a build of one thread |
|---|---|---|
| the library's calls alone | a session's state, a conduit, a place, a send half, a sender's name, the counts of a session's memory, the last stamp of a node's clock | a flag, a load and a store |
| a hand-in of the program's thread too | the transport's table, its links' wakes | locked, as in any build |
| a last commit of a lent place too | the counts, and the memory of the sessions | locked, in a build with `app-transport-lend` |
| a call of a shared handle too | the handle's state | locked, in a build with such a handle |
| a split of another segment sender | the process's pools, by the splits alone | the pools' lock a flag, the splits' own locked |

A hand-in reaches a session's memory: it wakes the links' wake by a counted waker, and the end of the last count gives
the memory back through the lock of the area it came from. A count kept with a load and a store would lose an update
there, and an area's lock that is a flag would let two threads in. So a hand-in lets go of nothing: it wakes by the
waker its side's slot goes on keeping, with the table's lock held, and leaves what it ended for the library's next call
(`wz_own::ONE_THREAD_LETS_GO`, `Performer::Program`). What it ended is counted as due like every other thing of the
table: the wakers of a link the session let go, and the run of rows that held its last one. A session's own release owes
the wakers its links' slots keep, so none outlives the session with the transport.

One door cannot keep that: the commit of a place lent to the program's stack (`app-transport-lend`) gives back what the
place kept, on the thread that makes it. A build with it keeps its counts locked (`threads-let-go` of `wz-own`).

A second door is older than this build: a handle of the additional features (an end-to-end sender or receiver, a
payload, a segment sender, a transfer's sender, receiver and endpoint, a supervisor, a replay cache) may be called from
several threads, and a catalog read by several (`crates/wz-capi-port/include/zext`). The promise stands in both arms,
so each handle's lock is one of threads whatever the build (`ThreadsMutex` of `wz-host-sync`). Such a call takes
nothing from the process's pools: the reason it is refused with is a sentence of the image (`tell_refusal`), and a
payload's values lie in the program's own storage. So their lock is the build's flag, and what zenoh-pico's own doors do
pays nothing for the promise. One door reaches the pools: a segment sender's split joins each piece in a block of them
under its own lock, which another sender's split does not hold. The splits take one more lock, of threads, for the join
and for the give-back (`beside_other_splits`), and nothing else takes it: only a split may stand beside a split, as each
handle's clause exempts the calls of that handle alone. It is not held while the callback runs, which may split on
another sender. A session's own functions called on another thread meanwhile are two calls at once, which
`session.h` leaves to the program; each handle's clause says so. The making of a handle, and the drop of the string its
refusal was told in, are under the general rule: they may come from any thread, one call at a time.

## 2. What a put runs

Counted by `files::locked_instructions` in `wz-capi-pico`, which steps the processor through the puts of a session of
one thread over the program's transport, on x86-64. Zenoh-pico's are 0.

| locked instructions a put | OT-1 | OT-2 | OT-3 |
|---|---:|---:|---:|
| in an open batch | 4, each a count | 0 | 0 |
| in an open batch, its bytes copied by the library | not read | not read | 0 |
| in an open batch, a time of the session asked for it | not read | not read | 0 |
| sent alone, with the pass that follows it | 16: 8 counts, 4 of the table's lock, 2 wakes, 2 of the time base | 8 | 8 |

The sent-alone put keeps the table's lock and the wakes: the program's thread may hand in bytes during it. A
program that puts bytes of its own (`z_bytes_from_buf` with no deleter, `z_bytes_from_static_buf`) takes no block.

| locked instructions a call of a shared handle | OT-3 |
|---|---:|
| a frame of an end-to-end sender | 2: its lock |
| the same refused, its reason read and dropped | 2: its lock |

## 3. The steps

**OT-1, the words the library's calls alone reach.** The send half is marked held, and a send is named, by a load and a
store. The transport's table and the links' wake wait on the host's lock of threads (`ThreadsLock`, `RawLock`) whatever
the build, where a build of one thread had made them flags that kept no thread out: a defect, and the reason the
library's own promise could not be switched on. A conduit is taken at one place for its write
(`Runtime::take_mutex_mut`): the write named at two takes was a function of its own, which cost the build of one
thread 5 instructions a put, 46 a declaration and 32 bytes of the second session's stack.

**OT-2, the counts.** The counts of a session's memory are kept with a load and a store, and a hand-in lets go of none
of them.

**OT-3, the switch.** `WZ_CAP_MULTI_THREAD` off turns `single-thread` on (`off_features` of `deploy/wz-config.toml`), so
the package's single-threaded libraries are the build this note measures. The declaration states it once, and what
builds from a configuration reads it there. The cost gate's pico cases each name their arm, as no configuration makes a
build of neither. None of those libraries holds a door that starts a thread of its own, which a build of one thread
refuses: `std`, the tasks of paths and the scouting beside a session are in no pico library. The package's own rule of a
single-threaded arm reads `off_features` too (`scripts/lib/pico_windows_package.py`).

## 4. What holds it

| | test |
|---|---|
| a hand-in beside a step, from another thread | `files::hand_in_beside_a_step` |
| the locked instructions of a put, batched and alone | `files::locked_instructions` |
| a hand-in that lets go of no count and of no run | `a_program_call_wakes_with_a_count_it_does_not_let_go_of_in_one_thread`, `a_run_a_program_call_retires_goes_back_by_the_library_in_one_thread` |
| a waker kept by its side, once, until the release | `a_wake_is_the_hosts_to_make_but_where_one_thread_lets_go` |
| the wakers of a link let go, back beside a link still held | `a_link_let_go_gives_its_wakers_back_beside_one_still_held` |
| the waiter of a withdrawn run's last link, ended by a hand-in | `a_waiter_of_a_run_a_program_call_ends_goes_back_by_the_library_in_one_thread` |
| no waker where the table's counts do not tell of it | `assert_counted` of `app_link_table`'s tests |
| a dropped session's memory, beside a session still open | `session_memory_beside_a_session` |
| a last commit beside a call of the library | `files::last_commit_beside_a_call` |
| a shared handle's calls from several threads, and two refused at once | `files::ext_handles_across_threads`, in both arms |
| calls made in turn by different threads | `calls_made_in_turn_may_come_from_different_threads`, in both arms |
| two segment senders' splits at once | `two_senders_split_at_once_on_threads_of_their_own` |
| a split inside another's callback | `a_callback_splits_on_another_sender` |
| a lock that keeps threads out in every build | `a_threads_lock_keeps_a_thread_out_in_every_build` |
| a mark of the send half, in both arms | `a_mark_of_the_send_half_reads_the_word_it_leaves_held` |
| a send named apart, in both arms | `each_send_is_named_apart` |
