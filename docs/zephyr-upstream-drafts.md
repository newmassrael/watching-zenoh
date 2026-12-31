# Reports drafted for upstream

Status: reference, 2026-12-10.

Drafts of what the workspace found in the projects it builds on, for the owner to send or not. Nothing
here has been posted. Each fix the workspace carries meanwhile is a patch of deploy/zephyr-patches; the
evidence is section 8 of `docs/mcu-speed-matrix.md`.

## 1. Zephyr: smsc911x drops every frame of 1,513 or 1,514 bytes

**Where.** drivers/ethernet/eth_smsc911x.c, `smsc_recv_pkt`, at daad7c59 and on main at 584f5160ebfc.

**What.** The packet length in the card's RX status word counts the 4-byte FCS. The driver allocates
`((pkt_size + 3) & ~3) - 4` bytes, 1,516 for a 1,514-byte frame, and writes that many. A packet of
family `NET_AF_UNSPEC` is capped by `pkt_buffer_length` (subsys/net/ip/net_pkt.c) at MTU + the
Ethernet header, 1,514 bytes, so the last `net_pkt_write` fails and the frame is discarded with no
counter moved. Every maximum-size frame is lost, among them the first IPv4 fragment of each datagram
larger than the MTU.

**Reproduce.** mps2/an385 on QEMU under user networking; send the board a UDP datagram of
2,000 bytes. Its IPv4 counters see the second fragment only and no datagram is delivered.

**Fix.** Allocate the frame's length (`pkt_size - 4`), write that many bytes, and read the remaining
words of the FIFO, the FCS among them, without storing them (deploy/zephyr-patches/0001).

## 2. Zephyr: smsc911x discards a frame by fast-forward regardless of its size

**Where.** drivers/ethernet/eth_smsc911x.c, `smsc_discard_pkt` and its callers, same revisions.

**What.** When no RX packet can be allocated, or a write fails, the driver discards the frame by
writing `RX_FFWD` and waiting for it to clear. The LAN9118 datasheet allows the fast-forward only for
a frame of four DWORDs or more and requires reading a shorter one out; the driver does not check. On
QEMU (below) every fast-forward desynchronises the FIFO.

**Fix.** Discard a frame by reading its DWORDs from `RX_DATA_PORT`, which is correct for every size,
and drop the fast-forward and its wait (deploy/zephyr-patches/0002).

## 3. Zephyr: a reassembled IP datagram is delivered after later packets

**Where.** subsys/net/ip/net_core.c, `net_queue_rx`, reached from `reassemble_packet` in
subsys/net/ip/ipv4_fragment.c (and ipv6_fragment.c) through `net_recv_data`; daad7c59 and main at
db08068f2e68.

**What.** The reassembled datagram is fed back while the RX thread processes its last fragment and is
appended to the RX queue, which already holds the packets the interface received after that fragment.
A sender that writes a datagram past the MTU and then a short one has them handed over back to back, and
the short one is delivered first. A protocol that reads datagrams in send order (a fragmenting transport
over UDP) drops both.

**Reproduce.** mps2/an385 on QEMU under user networking; send the board a 2,048-byte UDP datagram and a
100-byte one right after it; the socket reads the 100-byte one first, every time.

**Measured.** A zenoh subscriber on the board, 3,072-byte samples sent at about 42 a second, each a
2,048-byte datagram (two IP fragments) and a 1,110-byte one right after it: on daad7c59 with the two
smsc911x fixes above, every datagram reached UDP and the subscriber took 0 to 10 samples of the hundreds
sent in a cell, the few that arrived being those whose datagrams happened to come apart in time; with
this fix as well, 23 of 24 repetitions were measured at about 42 samples a second, each counting all but
0 to 4 of the samples sent over the cell (the 24th was one the emulator could not carry, with no drop in
the guest).

**Fix.** Queue a reassembled datagram at the head of its traffic class's RX queue, the place of the
fragment that completed it (deploy/zephyr-patches/0003). A class processed at once already delivers it
in order.

## 4. Zephyr: a datagram send asked not to wait waits up to a second for its packet

**Where.** subsys/net/ip/net_context.c, `context_sendto`, at daad7c59 and on main at 30fb4cf908fd.

**What.** The packet of a datagram is allocated with `PKT_WAIT_TIME`, one second, whatever wait the
caller states. A `sendto` with `ZSOCK_MSG_DONTWAIT`, on a non-blocking socket or with a `SO_SNDTIMEO`
below a second holds its thread for up to that second while the TX packets or their buffers are all
taken, and only then answers `ENOBUFS`.

**Reproduce.** Not reproduced on a board: read in the source.

**Fix.** Allocate the packet within the shorter of the caller's wait and `PKT_WAIT_TIME`
(deploy/zephyr-patches/0004).

## 5. QEMU: lan9118 RX_FFWD leaves the RX data FIFO's count behind

**Where.** hw/net/lan9118.c, the write of `CSR_RX_DP_CTRL` with `RX_FFWD`, read at v8.2.2.

**What.** The model advances `rx_fifo_head` by `rxp_size` (popping one word first when it is 0) but
neither lowers `rx_fifo_used` by the words skipped nor sets `rxp_size` to 0. The next frame is pushed
at `head + used`, past where the guest will read it, and every later read returns the wrong words, so a
guest that fast-forwards once never receives a well-formed frame again.

**Fix.** Lower `rx_fifo_used` by the words skipped and clear `rxp_size`, as the read path does when it
consumes a frame.
