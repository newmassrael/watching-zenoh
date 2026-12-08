# Examples

C programs that use the library, each a complete exchange that checks itself.

<!-- arm: multi-threaded -->
Each example is one C file that exchanges between sessions of one process, over the loopback
or, in `own_transport.c` and `pico_app_transport.c`, over a stack the program implements, and
exits 0 when every check held. An example whose comment states `expect-line:` lines prints each as
a line of its output, and the package's test holds its run to them. Every example but
`pico_app_transport.c` includes
`example_common.h` from the same directory. Build one as [a program is built](build.md), for instance
`cl /std:c11 /DZENOH_WINDOWS /I include examples\e2e.c release\lib\wz_capi_pico.lib`.

| File | What it shows |
|---|---|
| `config_file.c` | a session configured from one file (`zext_config_apply_file`), whose path is its first argument (`examples\config_file.json5`), a port the program inserts after it, two files refused, and a sample to that session |
| `profiles.c` | publication, subscription and a query under the build's defaults, then under two profiles chosen when the sessions open (`zext_config_apply_document`), and the documents the library refuses |
| `transports.c` | tcp, udp and a multicast group over the system's sockets; the group is joined only when `ZEXT_EXAMPLE_GROUP_IFACE` names an interface in `#iface=` form (on Windows, an adapter's interface GUID) |
| `own_transport.c` | the same three over a network stack of the program's own, registered with `zext_transport_*`: the guide to plugging in a TCP/IP stack that is not the system's, with partial sends, would-blocks, an asynchronous connect and a refused one |
| `pico_app_transport.c` | the same three over a transport the program supplies, with partial sends and would-blocks injected |
| `batching.c` | batching on and off, and a flush |
| `e2e.c` | end-to-end protection across a session: a sender, a receiver and its verdicts |
| `supervision.c` | supervision of a periodic stream that stops |
| `periodic.c` | a program's own periodic task over the run API |
| `periodic_step.c` | a session opened without its read task and stepped by the program each cycle (`zext_session_step`), its timers on a time the program moves one period per cycle (`zext_time_base_*`) |
| `keyed.c` | a keyed topic: two instances of one message on one key expression, told apart by a field of the payload, with the last value of each |
| `history.c` | history for a late subscriber: the last frames a publisher sent, replayed oldest first, then the live ones, each judged by an end-to-end receiver |
| `redial.c` | a client whose link is lost: the node it dialled closes, a new node listens on the same port, and the client dials it by itself, its put and its subscription going on over the new link |
<!-- arm: end -->
<!-- arm: single-threaded -->
The example is one C file of the single-threaded arm, run as two processes on one port, since a
session of one thread that dials waits in `z_open` for an answer only another process can give.
Each process exits 0 when every check of its role held, and the package's test runs the two and
holds both to it. Build it as [a program is built](build.md), for instance
`cl /std:c11 /DZENOH_WINDOWS /I include examples\pico_coop_single_thread.c release\lib\wz_capi_pico.lib`,
then run `pico_coop_single_thread listen <port>` and, beside it, `pico_coop_single_thread dial <port>`.

| File | What it shows |
|---|---|
| `pico_coop_single_thread.c` | a listening session with a subscriber and a queryable, and a client of it that puts, steps its session in its own loop (`zp_read`, `zp_send_keep_alive`, `zp_spin_once`) and gets until the answer says the put arrived |
<!-- arm: end -->
