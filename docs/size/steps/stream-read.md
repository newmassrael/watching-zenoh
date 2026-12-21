# The stream carriage's read, read by line, and its steps (LK3)

Status: design, 2026-12-10. Step **edge-LK3** of the register (`deploy/size_register.toml`),
taken by this lane from `docs/design/edge-doors-scouting-links-advanced.md` 3.4, where no step owned it. Its first
step, LK3a, was built (`045f1222ae`), measured larger and withdrawn (section 3); LK3b is the
next. Driver area, families `links` and `read-turn`.

## 1. The reading

`size_ledger_gate.py --explain --lines 'begin_initiator_for|StreamFlow|...' pico-client-coop-nostd`
at `ff844ae29d` (the image of `99a352ecbd`). The stream link's receive,
`StreamFlow::receive`, is one body of 1,900 B, by the lines its owner is read from
(`crates/wz-runtime-coop/src/stream_link.rs` at that commit):

| part | lines | B |
|---|---|---:|
| the handshake read through (the sieve: `sieve_from`, `sift`, its call after a read, `room_end`'s bound, `handshake_sieve.rs`) | 2179-2180, 2335-2350, 2437-2498, `handshake_sieve.rs` 107-126 | about 650 |
| no source line or frame | | 306 |
| the front of the buffer and the state between receives (`front`, `Behind::part` and `need`, the loop's arms) | 1524-1535, 1656-1661, 2242-2259 | about 450 |
| the part of a batch moved to the front, the read and its ends | 2282-2378, `wz-runtime-posix` `stream.rs` 561-569 | about 300 |
| the borrow of the buffer, the region, the session's hand-over | 2209-2221, `link_region.rs` 487-490, `driver_loop.rs` 1852 | about 150 |

zenoh-pico's read of a stream is `_z_link_recv_zbuf` and its transport's split, about 500 B
(`edge-doors-scouting-links-advanced.md` 3.2). The difference is not copies: the client holds one `StreamFlow` and one
framing (`StreamFraming::LengthPrefix`; `ws` and `serial` are compiled out), and the pool's
bookkeeping is out of the build (`session-unicast-accept` is off). It is what the receive does
that zenoh-pico's does not:

- **The handshake read through.** A link whose buffer is a session's lent table, sized to the
  batch the session advertises, meets a peer's handshake message longer than the buffer, and
  reads it through, passing over the extensions the session does not run
  (`HandshakeSieve`, `44407aa70d`). zenoh-pico reads into a buffer of 65,535 bytes and never
  meets one. It is a phase of the link's opening alone, yet it sat in the batch receive, in two
  places: where the front finds a unit too long, and after each read while a unit is read through.
- **The state between receives.** A batch is lent where it lies and stays there until the next
  receive, which reads the front once more only to say what lies behind it (`Behind`), and moves
  the part of a batch to the front only when it must read for its rest. zenoh-pico reads each batch
  whole, blocking, into a buffer it then hands over.

## 2. The steps

**LK3a, the handshake read through as one cold body out of the batch receive (withdrawn,
section 3).** The two
places the receive met a unit read through call one body, `StreamFlow::read_through` (cold, out of
line): it begins the sieve at the unit's length when none is being read through, and goes on with
what a read added otherwise, then writes the length the front reads. `sieve_from` becomes
`sieve_at`, which makes the sieve and hands nothing to it; `sift` is reached from that one body.
The batch receive keeps two calls and a test of one cell. Behaviour unchanged: the front finds no
unit too long while one is read through, since the sieve tells it a length the buffer holds, so
the body that begins a sieve never meets one under way. Tests: the receive's tests of the read
through stand unchanged (`a_handshake_longer_than_the_buffer_is_read_through_and_the_next_batch_after_it`,
`a_unit_read_through_has_its_length_written_at_its_start_or_is_refused`, the lean framing's two,
and the pool's in a build with `session-unicast-accept`). Estimate -150 to -400 B in the client:
the sieve's lines leave the receive (about 650), one body of them is added, and a copy of `sift`
the two places may each have inlined goes.

**LK3b, the state between receives read as one value (not started).** `spent`, `held` and
`behind` are three cells the receive reads at its start and writes at its end, and `Behind` keeps
a part's need in a `u16` with two values set apart (`UNREAD`, `WHOLE`), clamped on every write.
One value of the three, read and written once a receive, and the need held as the length the front
already read, would leave the loop its arms and no conversions. To be read by line on the receive
as it stands, and estimated then.

What stays, said plainly: the lend of a batch where it lies and the read through are behaviours
zenoh-pico does not have (it copies no batch less, and it holds 64 KiB a link where wz holds the
session's batch). `edge-doors-scouting-links-advanced.md`'s target of 700 to 900 B for the read and its wait assumed
neither; with both it is not reachable by structure alone. LK3b's estimate is set when it is read.

## 3. LK3a measured, and withdrawn

`size_ledger_gate.py --explain` at `045f1222ae` against `ff844ae29d`, the image's text less
`wz_cdylib_runtime`'s share (the panic step beside it): +175 B in pico-client-coop-nostd, +178 in
its on-use form, +365 in pico-peer-coop. The receive fell by 350 B (1,900 to 1,550), and the one
body, `read_through`, is 2,011 B: its own lines 712, `handshake_sieve.rs` 936 and
`wz-codecs`' `vle.rs` 305. The sieve's walk (`HandshakeSieve::take`, with the length reads it
makes) stood out of line while two places reached it; with one caller it was inlined into the
cold body, a copy of it the image did not hold before, and the body's own frame and spills (294 B
of no line) came with it. Read by line, the receive's share of the read through was its two calls
and their results, not the sieve, so no structure of the receive's alone moves those bytes.

The code is back as it was; the reading above stands for LK3b.

## 4. LK3b read by line

The receive's state between two receives, read by line at `ff844ae29d` (the receive is the same
on the tip it is read for): `Behind::part`'s clamp 82 B (`stream_link.rs` 1656), `Behind::need`
36 (1661), the loop's three ends that write it 37 (2243-2245), the reads of `spent` and `held`
at the start 14 and their three writes at the end 22, the test of the need before the front is
asked again 14: about 205 B of the 1,900.

One value of the state, written once a receive, removes the second inlined copy of the clamp (the
part is written at 2244 and 2348) and a get and a set of the cells: -50 to -80 B. The clamp itself
stays: the need is a `usize` the front answers and the state a `u16` that keeps two values apart
(`UNREAD`, `WHOLE`), so a link's state takes two bytes. The rest of the receive is behaviour,
the lend of a batch where it lies and the read through, which no shape of the state moves.

The step stays registered, behind the larger steps, at that estimate: a gain measured is applied.
