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

Step **sieve-W** (not started, no design yet): read how zenoh-pico 1.10.2 receives such a message
(its handshake's receive and its batch bound) and decide, by that reading, whether the work belongs
to the zenoh-pico preset's contract. If zenoh-pico refuses the message, the work is a W (work
zenoh-pico does not do) and the preset turns it off by a switch, as the peer's W switches are
(`docs/size/steps/peer-proportion.md` section 4); if it takes it in another form, the form is the
step's design. No byte is estimated before that reading.
