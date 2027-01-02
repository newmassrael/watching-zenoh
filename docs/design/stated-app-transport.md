# A transport the program states, reached through one table per ABI

Replacement D1a. A program that never states a transport of its own should link none of the
bodies that drive one. Today the choice between the host's links and the program's is a value
tested while the open runs (`crates/wz-runtime-coop/src/either_links.rs`), so every body of both
sides is reachable by name.

Status: step 1 is done (the size pins). Nothing below it is built. The design here was read from
the code and reviewed, and no part of it has been compiled. An earlier attempt (branch
`size-030-d1a`, not to be landed) added a word to every link and kept `crates/wz-runtime-coop/src/either_links.rs`. The
pico reading and the per-case byte targets that a structural replacement's note carries are not
written yet, and neither is its size register row.

## 1. The form

- One static table of functions for each ABI, naming the program side's bodies. The door that
  states a transport is the only code that names the table.
- The session holds the host's links, or the program's state in the same place (a union), with a
  nullable table pointer where the enum's tag was. Never a separate allocation.
- A call into the program's side is one indirect call.
- `crates/wz-runtime-coop/src/either_links.rs` and its tests are deleted; the tests move to the new holder.

## 2. Memory: no word more than before

`crates/wz-capi-pico/src/session.rs`, `mod stated_transport_size_tests`, holds the sizes. It is
compiled only with `app-transport` and `time-base` on and `transport-link-quic` off, on a
64-bit target. Without `time-base` the program's waits, and so its links, listener and the
joined waits, are 16 bytes smaller; those forms are not pinned.

Not pinned yet: `AppTransport` (its shared allocation), the config's transport field and the
drive thread. Pin them on the base before step 2.

## 3. Steps, each compiling with its test targets

1. Size pins. Done.
2. The table's type and its pointer's slot in the transport. `AppTransport` (`crates/wz-session-core/src/app_transport.rs`) has no spare word: put the table pointer where
   `thread: Option<fn() -> usize>` is and make the reader the table's first member. The doors
   that pass a reader are `crates/wz-capi-pico/src/app_transport.rs` and `crates/wz-capi-pico/src/drive_mode.rs`,
   `crates/wz-capi-c/src/app_transport.rs` and
   `crates/wz-capi-c/src/drive_mode.rs`, `crates/wz-zenoh/src/api/program_transport.rs` and
   `crates/wz-capi-coop/src/program_port.rs`. Check at each that the
   reader is one of a fixed few before writing its statics. Tests of `wz-capi-coop`,
   `wz-runtime-coop` and `wz-session-core` pass readers to `over_port` too. `wz-session-core`
   cannot name the runtime's types, so what the table says of the links must be erased there
   and recovered soundly (never a reference to the first member cast back to the whole).
3. Wrappers `Program<T>(ManuallyDrop<T>)` for the program's waits, listener, dial, group, group
   receive and links, each implementing its trait and `Drop` through the table.
   `ManuallyDrop` keeps the niches that the listener and joined-waits enums are encoded in;
   `MaybeUninit` would not. Point each ABI's alias at `EitherLinks<HostLinks, Program<AppLinks>>`,
   pico first. The pins stay green.
4. The config and the drive thread. Their clone and drop of `TransportHold`, `caller`,
   `end_drive`, `settle` and the refusal of a locator go through the table. The earlier branch
   found the call sites (commits 9efdd0d6469, e4bf49b6427, 77dc23f0daf, ab145f04e39).
5. The new holder, in place of `EitherLinks`, and the deletion of `crates/wz-runtime-coop/src/either_links.rs`.
6. This note's tables and the size register row.

## 4. Points the shape depends on

- The table is found through the transport a value already holds, so the listener and the joined
  waits need no word of their own. Make the lookup a trait, so that the test doubles of
  the moved tests, which hold no transport, can answer with a table of their own.
- `AppDial` holds no transport once it has answered (`asked` is `None`). It then needs no table:
  it polls to nothing, names no wait, and its drop has nothing of the program's. Assert that
  what remains (`LinkPlace`) needs no drop.
- With `link-settings` a session may hold both stacks, and the pinned sizes leave no byte for a
  third state beside the pointer. Read how each ABI chooses between the program's links alone
  and both: if alone is never built there, null or not is enough; otherwise use the pointer's
  low bit or a second table.
- The sockets: read `crates/wz-runtime-coop/src/erased_socket.rs`, `crates/wz-runtime-coop/src/ip_link.rs` and
  `crates/wz-runtime-coop/src/link_body.rs` first. If a placed
  socket's table is made where the socket is placed, sockets are reached only from the dial and
  listener bodies and need no wrapper; if shared code matches on the socket's type, wrap them.

## 5. Where the choosing type is named

- `crates/wz-capi-pico/src/session.rs` (the `PicoLinks` alias, its construction, the one-engine test).
- `crates/wz-capi-c/src/session/coop_engine.rs`, `crates/wz-zenoh/src/api/session/coop_engine/links.rs`.
- `crates/wz-capi-coop/src/lib.rs` (the re-export) and its tests `crates/wz-capi-coop/src/tests/app_step.rs`,
  `crates/wz-capi-coop/src/tests/group_congested/program_wait/two_stacks.rs`.
- `crates/wz-runtime-coop/src/app_link.rs` (its tests name `JoinedWaits`), `crates/wz-runtime-coop/src/lib.rs`, and doc comments in
  `crates/wz-runtime-coop/src/session_drive.rs`.
