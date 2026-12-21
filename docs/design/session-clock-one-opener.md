# One opener of a session's clock, word and links

A cooperative session on a program's time base reads its clock through a reference that holds
nothing (`TimeBaseClock`, `crates/wz-capi-coop/src/time_base.rs`): what keeps the time base alive
is the session's word, the room its engine is woken from (`clock_moves`), which the engine lets go
of after every other part of its state. So the clock is sound only where every copy of it lives
inside the engine that holds the word. Each C ABI made that clock itself, with its own
`unsafe { TimeBaseClock::of(..) }`, its own word, and its own links over the clock, and its own
safety argument for why no copy escaped. This replacement makes the three one.

## 1. The structure

`crates/wz-capi-coop/src/session_time.rs` holds the one place the clock is made:

- `MakeLinks<C>`, an `unsafe trait`: what makes a session's links over the clock its timers read,
  in two steps: `parts`, every part of them that may be refused, then `links`, the links of those
  parts, which nothing refuses, so they are made as the engine's argument itself. The implementor
  carries the contract (the clock and its copies stay in the parts and the links it answers),
  the standard form for a contract the caller of a generic cannot check. Each ABI's existing body
  that makes its links becomes the trait's two steps; no new link-making body is written. Where a
  refusal falls among the links (the zenoh and zenoh-c ABIs) the parts are the links themselves.
- `TimedLinks { time_base, host, links }`: what an open hands, the time base or none, the host's
  clock, and the ABI's maker. `TimedLinks::clocked` makes the clock by the one
  `TimeBaseClock::of` (`clock_of`) and the parts over it, answering the maker's refusal; its
  `Clocked` borrows the time base, which holds the clock until the assembly.
- `Session::assemble_timed(clocked, ..)`: sets aside the word's room (a heap that refuses it
  answers `OpenError::HeapRefused` before a link is made), makes the links of their parts as
  `Session::assemble`'s argument itself, never a value of the open's frame handed on (the shape
  the pico ABI's open lands its links in), and gives the config the word. Its answer is
  `Session::assemble`'s own, so a build without `time-base` assembles as it did before the
  opener: no word, no wrapper of the answer, the links built in place. An ABI's maker therefore
  holds what its links are made of at the assembly: the zenoh ABI takes its certificate material
  out of the plan (`links::HostPlan`) before the plan becomes the engine's config.
- `TimedLinks::within_call`: a maker whose links are `()` (a scout's window) runs on the same
  clock within its call, with no word: the borrow of the time base holds it for the call.
- `scout::scouted::start_on_session_clock`: the one start of a session's scouting, on a copy of
  the engine's own clock, taken in the thread that holds the engine. For a session on no time
  base the engine's clock is the host's, so an ABI that timed its scouting by the host's clock
  reads the same time (`tests/scouting_clock.rs`).

A build without `time-base` has the same text: the time base is an uninhabited type, so an open
hands `None` in either build and feature unification cannot split the signature.

## 2. Steps

| Step | ABI | What it deletes |
|------|-----|-----------------|
| ONE-clock-1 | zenoh (`crates/wz-zenoh/src/api/session/coop_engine.rs`) | `session_clock` (both forms), the open's own `unsafe` clock and `clock_moves`, the ABI's `SessionClock` form; `links::made` becomes `links::Made`'s `parts`. The zenoh-c ABI's scouting start moves to `start_on_session_clock` here too, so `scouted::start` has no caller outside the opener. |
| ONE-clock-2 | zenoh-c (`crates/wz-capi-c/src/session/coop_engine.rs`) | its `SessionClock` form, the open's `clock_moves` and `unsafe` clock; its links' body becomes `HostMade`'s `parts`. `z_scout`'s window runs through the opener too (`Survey` by `within_call`, whose answer holds no clock), so it runs on the config's time base again. `StartWindow::hold` (every ABI's) counts its window on the session's clock instead of the wall clock, so a router on a time base is held `scouting/delay` of the program's time; the refusal of a router on a time base, whose reason was the tokio node's wall-clock timers, is not brought back. |
| ONE-clock-3 | pico (`crates/wz-capi-pico/src/session.rs`, `time_base.rs`, `scout.rs`) | `time_base::session_clock`, its `SessionClock` form and `clock_moves` re-export, the open's own word and `unsafe` clock; `LinkSources` becomes the `MakeLinks` impl, whose `parts` makes the TLS and DTLS halves over the clock it is handed (`LinkParts`) and whose `links` hands them to `session_links`, built as the assembly's argument. The scout call's own `unsafe` clock (`scout.rs` `window::clock_of`, both forms) goes: its window (`window::Window`) runs by `within_call`. Every ABI names its clock `SessionClock<host clock>`, so the type does not move with `time-base`'s unification. |

### Wall-clock reads left on the cooperative path

Read by grep of `Instant::now`, `SystemTime::now`, `host::clock()` and `thread::sleep` over
`wz-capi-coop`, `wz-capi-c`, `wz-runtime-coop`, `wz-runtime-posix` and `wz-router-core`, tests
left out. Moved onto the session's clock by step 2: `start_window.rs` (the start window and a
router's hold) and `wz-capi-c`'s scout survey. Left on the wall clock, as wall time and not a
timer: `wz-capi-c/src/fetching.rs` `ntp64_now` (a timestamp) and `wz-capi-c/src/zenoh_ext.rs`
(the now of a time range's parameters). `wz-runtime-posix/src/scouting.rs` `group_socket_reads`
reads the wall clock for a datagram window; only its tests call it.

After step 3, with `wz-capi-pico` added to the grep. Moved: pico's open and its scout window. Left,
each a pause or a clock of another owner, not a session's timer:

- `wz-capi-coop/src/start_window.rs` sleeps `WINDOW_LOOK` (10 ms) between looks; the window is
  counted on the session's clock.
- `wz-capi-coop/src/scout.rs` `SurveyIo::rest` and `scout/autoconnect.rs` `rest` sleep the host
  thread between two windows of a survey; the windows count on the session's clock, the rest does
  not, so on a time base that stands still a survey still moves on to its next window.
- `wz-router-core/src/router_forward/tables_cell.rs` `synchronize` backs off while a reader holds
  a replaced table: a grace period, not a time.
- `wz-capi-pico/src/door_reads.rs` `Clock::of` reads the host's clock for a door handed a null
  time base, which is that door's contract; `config_e2e.rs` counts its judges' silences from the
  catalog's open on the host's clock, which is made with the config, before any session.
- `wz-runtime-coop/src/udp_link.rs` sleeps a pause a test asks for (`model` only).

## 3. The verdict

A structural replacement (owner rulings 2026-11-29, 2026-12-17): each step lands when ready, its
four images measured and written in its register row. The finished replacement is judged on: one
`unsafe` clock in the tree (`session_time::clock_of`) and one per ABI in its `unsafe impl`, no ABI
that makes a clock of its own, every image at or below the base, and RAM +0. The bodies are moved,
not added, so the target is 0 B on every image; a step whose inlining moves bytes says so in its
row.

The opener is tested where Miri reads it (`session_time::tests`, `std` and `time-base`): a window
reads the host's clock with no time base and the program's with one, and a refusal is answered.
The assembly on a time base is tested end to end by the zenoh-c ABI (`tests/it/files/time_base_open.rs`).
