# Behaviours an open states as pointers

An open that names its behaviours (`zext_open_named`) already refused a config that asked for one
the program left out, and still linked every body. This note is the form that lets the linker drop
them.

## 1. The form

- The config of an open holds, beside its keys, what carries out each behaviour: a pointer a
  behaviour, none until a door states it (`Carried`, `crates/wz-capi-pico/src/carried.rs`).
- The object a program names a behaviour by holds the function that writes its pointer, so naming
  the behaviour is what links its bodies. A program that never names it refers to none of them.
- Every open that names nothing (`z_open`, `zext_open`, the open of a table) states every
  pointer. pico's programs change nothing, and a program that takes one of these links what it
  linked before.
- A body that stays asks the pointer where it asked a policy or a build before. Where the pointer
  is none it refuses, as the named open already did by name.

A call through a pointer stands on a path of the open alone. No pointer is read while a message is
put or heard.

## 2. Pre-shared keys

The secure channel of a `tls/` link of a pre-shared key is made by the maker the open states
(`wz_capi_coop::tls::PreSharedKeys`). The channel's policy of a key holds what configures a
session of it on the C side, so a program that makes no such policy does not refer to the C
configuration. The library's own handshake code of a pre-shared key is chosen by version and mode
inside vendored code and stays.

## 3. Datagram TLS: what makes a session or a port

`dial-dtls` and `listen-dtls` each state the call that makes one
(`wz_capi_coop::tls::dtls::DtlsCalls`): a dial's session over a socket of its own, and a port
over the socket it binds. An open that states neither refuses the link. The two key lists of a
`HostDtls` are held at their length, which pays for the two pointers in the session's memory.

Still linked in a program that names neither: the reads and writes of the two socket types, and
with a port's reads the accepting handshake and the C setup of a key; the placing of a dial's
link; the port the host's stack listens with over a `dtls/` socket, and the listener that
dispatches to it by name. A session holds every socket behind a rank its place dispatches on
(`erased_socket`), so a socket type the place names is linked whether or not one is ever made.
Unlinking them is not built, and this replacement closes without it. A socket type would have to
call through a table: every program that names nothing would grow by that table, and every
datagram on a `dtls/` link would pay an indirect call it does not pay now. No image of the gate
takes the named open, so nothing measured would get smaller in return. It is to be taken up only
in a form that adds no byte to those programs and no cost to a datagram.

## 4. A config's group rows

A behaviour a door alone states needs no name to be left out: the door writes the pointer, and a
program that calls no such door refers to none of its bodies, whichever open it takes.

The admission of a config's group rows is such a behaviour. The rows hold the pointer
(`StatedGroups`, `crates/wz-capi-pico/src/session_groups.rs`), written by the one function that
holds a row, so `zext_config_group`, a document's `zext/groups` and listen list, handed as text
or as a file, and an open table state it. Those ways are listed once, in the test
`every_way_to_state_a_group_row_states_what_admits_it`. The open asks the pointer where it asked whether
the config states a row. The group the listen key names is joined as before.

## 5. A closed key set

The searches of a closed key set are named by the constructor of the table
(`KeyCatalogue::try_new`, `crates/wz-session-core/src/key_catalogue.rs`), which the door of a
stated set calls. The table of no key, which a closed session given no set is held to, holds none
and finds nothing, so no policy door has to carry the searches: a policy that closes a session
without a set refuses every key, as before. The gate and the router keep their test of whether a
table is held.
