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

In a build with `dtls/` links the datagram sessions still make their keys directly, so the C
configuration stays linked until that behaviour is behind its own pointer (section 3).

## 3. Datagram TLS

Not built. The `dtls/` dial, the port's listener and the sockets both hold are still typed into
the host's link stack, which the session's links are composed of.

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
