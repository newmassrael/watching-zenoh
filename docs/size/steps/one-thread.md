# A build of one thread

The register's steps `OT-1` and `OT-2` (`deploy/size-steps/register`), the publish and declare cells of the library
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
| the library's calls alone | a session's state, a conduit, a place, a send half, a sender's name | a flag, a load and a store |
| a hand-in of the program's thread too | the transport's table, its links' wakes, the counts a hand-in lets go of | locked, as in any build |

A hand-in reaches a session's memory: it wakes the links' wake by a counted waker, and the end of the last count gives
the memory back through the lock of the pool it came from. A count kept with a load and a store would lose an update
there, and a pool's lock that is a flag would let two threads in.

## 2. What a put runs

Counted by `files::locked_instructions` in `wz-capi-pico`, which steps the processor through the puts of a session of
one thread over the program's transport, on x86-64. Zenoh-pico's are 0.

| locked instructions a put | OT-1 | OT-2 |
|---|---:|---:|
| in an open batch | 4 at most, each a count | 0 |
| sent alone, with the pass that follows it | 16 at most: 8 counts, 4 of the table's lock, 2 wakes, 2 of the time base | the 8 counts gone |

The sent-alone put keeps the table's lock and the wakes: the program's thread may hand in bytes during it.

## 3. The steps

**OT-1, the words the library's calls alone reach.** The send half is marked held, and a send is named, by a load and a
store. The transport's table and the links' wake wait on the host's lock of threads (`ThreadsLock`, `RawLock`) whatever
the build, where a build of one thread had made them flags that kept no thread out: a defect, and the reason the
library's own promise could not be switched on. A conduit is taken at one place for its write
(`Runtime::take_mutex_mut`): the write named at two takes was a function of its own, which cost the build of one
thread 5 instructions a put, 46 a declaration and 32 bytes of the second session's stack.

**OT-2, the counts and the switch.** The counts of a session's memory are kept with a load and a store where no hand-in
lets one go, which takes a hand-in that wakes with no count of its own. Then `WZ_CAP_MULTI_THREAD` off turns
`single-thread` on in the package. Until then the package keeps the host's locks: switched on over counts a hand-in
lets go of, the library would promise what it does not keep.

## 4. What holds it

| | test |
|---|---|
| a hand-in beside a step, from another thread | `files::hand_in_beside_a_step` |
| the locked instructions of a put, batched and alone | `files::locked_instructions` |
| a lock that keeps threads out in every build | `a_threads_lock_keeps_a_thread_out_in_every_build` |
| a mark of the send half, in both arms | `a_mark_of_the_send_half_reads_the_word_it_leaves_held` |
| a send named apart, in both arms | `each_send_is_named_apart` |
