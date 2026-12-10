# The handshake sieve: a cell zenoh-pico counts no body for

## 1. The cell

`HandshakeSieve::take` (`crates/wz-session-core/src/handshake_sieve.rs`) is 1,127 B in the
sessions area of every case of the size ledger, and zenoh-pico's side of the explain reports holds
no body the register's family `sieve` names (the rows of `deploy/size_register.toml`). It is
the only body of the family.

## 2. The work, and the step

The sieve reads an Init or an Open longer than the link's buffer through, passing over the
extensions the session does not run as their bytes arrive, so the message is read in the memory the
link already holds. A link's buffers hold the widest handshake message of the pinned release; a
peer may still send a longer one (an extension of a later release, an authentication extension of
credentials this session does not hold), and zenoh's reader passes over every extension it does not
know (`commons/zenoh-codec/src/transport/init.rs` @
`has_ext = extension::skip(reader, "InitSyn", ext)?;`, and
`io/zenoh-transport/src/unicast/establishment/ext/auth/mod.rs` @ `(None, None) => {}` for an
acceptor that holds no credentials). Without it a link would refuse a
message zenoh takes.

Step **sieve-W**, the reading. zenoh-pico 1.10.2 reads each handshake message into one buffer
of its unicast batch (`vendor/zenoh-pico/src/transport/common/rx.c` @
`_z_zbuf_t zbf = _z_zbuf_make(Z_BATCH_UNICAST_SIZE);`). On a stream, a length past what the buffer
can still take is refused before a byte of the message is read
(`vendor/zenoh-pico/src/transport/common/rx.c` @ `return _Z_ERR_TRANSPORT_NO_SPACE;`), and the
handshake ends; on a datagram, the socket's read is cut at the buffer and the message's decode fails
on its missing tail. So zenoh-pico refuses a handshake message longer than its batch: the sieve's
work is a W, work zenoh-pico does not do.

The decision (coordinator, 2026-12-10, option (a)): the sieve becomes a capability of its own,
`handshake-sieve` (`CONFIG_WZ_CAP_HANDSHAKE_SIEVE`, with its ABI capability number), on in wz's
own builds and `upstream_off` for the zenoh-pico preset, as the peer's W switches are
(`docs/size/steps/peer-proportion.md` section 4). A build without it ends a link whose handshake
message is longer than its buffer, as zenoh-pico does, and links none of the sieve's bodies; a build
with it reads the message through as today. Both forms are tested, and the census and the
capability-cost legs name both. The preset keeps parity with zenoh-pico; wz keeps the work above it.
Owner: lane `sizemisc`.

The capability carries the code and the session policy of the same name turns it on
(`docs/design/behaviour-capabilities-as-policies.md`): a build that carries it opens a session at
off, as zenoh-pico's, and at on under zenoh's and zenoh-c's originals and the extended profile. A
link no session told reads the message through.
