# A socket reached by its one type where the place names one

Status: design, 2026-12-10, step **drv-F1** of the register (`deploy/size_register.toml`), on
`46de81deb7` (the flows a body holds, `link_body::Flows`). Driver area, family `links`.

## 1. What grew, and why

The client's driver area read 18,299 B at `5c303e783d` (2026-11-30) and 26,692 B on 2026-12-09,
both explain reports of `pico-client-coop-nostd` on one machine and toolchain; its `links` family
went from 3,996 to 9,074 B. The largest new owner is `wz_runtime_coop::erased_socket`, 1,838 B
(2026-12-03, `d52e985435`): a link holds its platform socket in a place beside the table of the
socket type's calls (`SocketOps`), and every system call of a flow is one indirect call through
that table. Its bodies in the client are the table's forwarders, one per call and socket type
(`stream_connected` 346, `datagram_send_to` 168, `datagram_try_recv` 165, `datagram_recv_waiting`
162, `stream_write` 130, `stream_try_read` 112, ...) and the refusals of the other flow's calls
(`no_read`, `no_recv`, `no_write`, `no_lend`, `no_send_to`, ...), every one kept because the table
names it.

The table buys one body of each flow for every socket of every platform a build composes (a host's
streams beside the streams a `ws/`, `unixpipe/`, `serial/` or `quic/` stack wraps, the program's
transport beside the host's), as zenoh-pico's link value holds its platform's function pointers
(`vendor/zenoh-pico/include/zenoh-pico/link/link.h` @ `typedef struct _z_link_t {`). A build whose
place names one socket type for each flow buys nothing with it: the client's place is
`OneOf<PosixUdpSocket, OneOf<PosixTcpSocket, NoStream>>` (`ip_stack::IpSockets` with no secure
channel), so its datagram flow only ever holds `PosixUdpSocket` and its stream flow only
`PosixTcpSocket`, and still pays two layers of dispatch per call: the body's flow tag
(`LinkBody`) and the socket's table.

## 2. The structure

One layer of dispatch where the build fixes the socket type, the table only where it does not, by
one fact of the place type, read as a constant the way the body's flows are (`Flows`):

- **`SocketPlace`**, a trait of the place a composer states, with two constants: the one datagram
  socket type its datagram flow holds and the one stream type its stream flow holds, each as that
  type's table and identity (`OneSocket`), or none where the place holds several. `OneOf<A, B>`
  states none: a composer that nests places holds several types, and its links reach every call
  through the table, as today.
- **`StackSockets<U, S, T>`**, the place a stack of a datagram socket `U`, plain streams `S` and
  secure channels `T` states for its own links (`IpSockets`, `SlotSockets`): `U` for the datagram
  flow; for the stream flow `S` where the stack carries no secure channel (`T` is `NoStream`,
  `StreamSocket::CARRIED`), `T` where it carries no plain stream, none where it carries both.
  `OneStream<S>` and `OneDatagram<U>` name the place of a link over one socket type.
- **`ErasedSocket<P, F, W>`**: `W` is the side the holder serves (`DatagramSide`, `StreamSide`),
  which the flow states (`StreamFlow`; a holder of either side, `AnySide`, read as the side its
  framing names). Each call reads `P`'s constant for `W`:
  a fixed side calls its type's table entry as a constant, so the compiler calls the socket's own
  method directly and inlines it, and the holder keeps no table (`ops` is `None`); a side with no
  fixed type reads the table it holds. The meaning of every call is the same in both forms: the
  forwarders are the same functions, reached directly or through the table.
- A socket held in a fixed side is the place's type: the holder checks the identity of the type it
  is given against the place's (a comparison of two constants, which the compiler removes), so a
  socket of another type is refused before it is read as the place's. A serial line, held by a stream
  flow, is refused at compile time in a place whose stream side is fixed.

What does not change: the place's layout (`fits`, `placed_in`), the flows' code, the body's flow
tag, a composer's `OneOf` place (every `ws/`, `unixpipe/`, `serial/`, `quic/` and program
transport build), the C ABI's surface.

## 3. Estimate and verdict

The client's `erased_socket` owner is 1,838 B; with both sides fixed no table and no refusal is
compiled, and each forwarder is inlined into the flow's one call of it. Estimate -600 to -1,500 B
in the client's driver area, the peer alike; 0 in the api twin, whose place is a `OneOf`. The
verdict is the explain report of `pico-client-coop-nostd` and `pico-peer-coop` against
`46de81deb7`: the `erased_socket` owner and the `links` family, and the driver area whole.

## 4. Tests (each red before its code)

- A fixed side answers each call of the socket it holds, the table's form and the fixed form
  answer the same calls the same, and a fixed holder keeps no table (`erased_socket` tests).
- `StackSockets` names the one stream type of a stack that carries one, none where it carries
  two, and the datagram type always (`ip_stack` tests).
- A socket of another type held in a fixed side is refused (a test that expects the panic).
