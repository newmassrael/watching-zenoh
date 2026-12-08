# Threads and callbacks

How a session moves in each threading arm, on which thread a callback runs, and what a callback may
call.

## The two arms

The library's engine is the cooperative one: a session moves only when it is stepped, as a
zenoh-pico session does. zenoh-pico has two arms, and so does this library. In the single-threaded
arm the program steps the session itself with `zp_read` and `zp_spin_once`, and every callback
runs inside those calls. In the multi-threaded arm the session is stepped by its read task: a thread
`z_open` starts unless the open's options set `auto_start_read_task` to false, and which
`zp_start_read_task` and `zp_stop_read_task` start and stop. A program written for one arm links a
build of that arm: the two arms differ in the size of types a program allocates.

## This package's arm

<!-- arm: multi-threaded -->

This package is the multi-threaded arm (its `config.h` defines `Z_FEATURE_MULTI_THREAD` 1). The
read task reads, keeps the lease and runs every callback;
while it is stopped the session reads nothing and sends no keep-alive, and a put still writes, on
the caller's thread. A callback runs with no lock of the library held, so it may call into the
session; what it shares with the program's own thread the program locks, or it reads samples
through a ring or fifo channel and pulls them with the channel's `try_recv`. The order a program
with its own scheduler calls the
run API in is written in `zext/session.h`, in its section [the periodic run API](ref-session.md#s-the-periodic-run-api), and
`examples\periodic.c` runs it. A program that opens its session without the read task steps it
itself, once a cycle or more, with `zext_session_step`, whose bound is how long the step may wait
for input; `examples\periodic_step.c` does, on a time base the program moves (`zext_time_base_*`).
<!-- arm: end -->
<!-- arm: single-threaded -->

This package is the single-threaded arm (its `config.h` defines `Z_FEATURE_MULTI_THREAD` 0). The
library starts no thread: the program's own loop reads what arrived with `zp_read`, keeps the lease
with `zp_send_keep_alive` (and a group's with `zp_send_join`) and runs what is due with
`zp_spin_once`, and every callback runs on the program's thread inside one of those calls. A
session that dials waits in `z_open` for the far end's answer, so a second session of the same
thread can never give it: two sessions that talk to each other are two processes, or two threads
each stepping its own session. zenoh-pico's mutex, condition variable and task doors and the read
and lease task doors are declared in the multi-threaded arm alone, and so are the library's own
doors that step a session in place of the read task (`zext_session_step`, `zext_config_set_drive`),
which this build does not have: here the program steps every session itself.
<!-- arm: end -->

## Callbacks

A build on the cooperative engine (`os-host`) hands a put to the session's own subscribers
inside the put, as zenoh-pico does. A subscriber's callback is called with no lock of the library
held, so it may run on two threads at once, and a put made inside a subscriber's callback that
reaches that same subscriber calls the callback again from inside itself, before the put returns,
as zenoh-pico's recursion does. The order of the callbacks is the section [callbacks](ref-handles.md#s-callbacks) of `zext/handles.h`.

A liveliness subscriber declared with history is handed the tokens the session already knows
inside the declaration, before its peers are asked for the rest, as zenoh-pico's is: on the
declaring thread, one at a time with no lock of the library held, every one of them whatever their
number, and from inside a callback as well.
