# Which size step is taken next

Status: rule, 2026-12-13 (coordinator), on the register's figures of that day. Sections 1 and 2 say
how a step is chosen and what the estimates before it came to; section 3 holds the losing rows the
steps landed until then leave to no design.

## 1. The rule

1. **An estimate of one body in place of several is counted again before code.** The estimate is
   read off the symbols of the image main builds now, not off the design that states it: the bodies
   the step deletes are named, each is looked up in the explain report of main's tip
   (`size_ledger_gate.py --explain <case>`), and what it holds there is the estimate. A body that is
   one instance already, that the case does not link, or that is inlined in its one caller counts
   as 0.
2. **A step whose count falls below half its estimate is ranked by the count**, and its design says
   so in the same commit.
3. **The larger count goes first**, and a step that deletes a body beside the one that replaced it
   goes before one that writes a new body.
4. **A step is measured as it lands** (`scripts/size-verdict.sh`), and its figure goes to the
   register's `measured` whatever it is, 0 and a growth included.

## 2. What the estimates came to

The steps landed by 2026-12-13 that hold both an estimate and a measure, on `pico-api-coop-nostd`
(bytes removed; the middle of an estimate is half its low and high together):

| steps | count | estimates, low to high | their middles | measured | measured over middle |
|---|---:|---:|---:|---:|---:|
| all | 22 | 14,690 to 39,433 | 27,062 | 23,456 | 0.87 |
| middle of 2,000 B or more | 6 | 10,800 to 28,983 | 19,892 | 11,281 | 0.57 |
| the same without codec-C10 | 5 | 8,800 to 24,983 | 16,892 | 3,430 | 0.20 |
| middle under 2,000 B | 16 | 3,890 to 10,450 | 7,170 | 12,175 | 1.70 |

The sum hides what it is made of. codec-C10 (2,000 to 4,000, measured 7,851) and D5-left (0 to
2,500, measured 4,311) hold more than half of it. The large estimates that were of one body in
place of several came to a fifth: AX-2a 1,976 of 4,000, D8-left 635 of 2,692, GK2 621 of 2,950,
get-G1 185 of 4,750, codec-C11 13 of 2,500. Over the 22 steps one by one, the middle ratio of
measured to estimated is 0.64.

What this does not say: 55 of the 99 steps that landed have no measure, so these ratios are of
the steps that were measured and not of all. Each figure is against its own base, so a sum of them
is not the difference of two images.

## 3. The rows the landed steps leave

46 steps had landed and stood in the register as waiting on a branch or not started, and D6-left was
closed with no code; filed, they reach no row any more, and 77 losing rows were left to no step. The rows are of `f4a5cf0e13`
(2026-12-10), before any of those 46 landed, so each step here begins with the same act: the
four cases read again (`size_register_gate.py --refresh`), and section 1 applied to what is left. A
row that reads at or under zenoh-pico then is closed with no code.

| step | rows | over zenoh-pico at `f4a5cf0e13`, api / client / peer | what is known of them |
|---|---|---:|---|
| left-doors | the doors area | 45,588 / 13,797 / 17,068 | the largest area with no step; the edge steps DR1 to DR4, DS1, SW1 and SW2 landed after the reading |
| left-read | the read turn, the inbound records and the transport | 54,204 / 14,301 / 27,957 | no body is there twice (`docs/design/receive-one-reader.md` 8.9): at `6e81be7263` the api image holds `Session::look` 9,083 B, `SessionState::look` 7,329, `session_turn` 6,161 and `pump` 4,693, and the client's 1,258 and 1,979 of the two looks; read by line, with their targets and the steps LR-1 to LR-5, in `docs/design/d6-one-lock.md` 14 |
| left-platform | the locks, the waits, the tasks and the admin space | 2,782 / 641 / 707 | each side lock has a reader outside the session's lock (`docs/design/d6-one-lock.md` 13); irb-R1 landed after the reading |
| left-advanced | the advanced planes of the session, driver and transport | 7,626 / 0 / 0 | AV2 and AV3 landed after the reading |
| left-matching | write filters and matching listeners | 2,252 / 1,202 / 1,159 | one told writer (S2-1 to S2-4) landed after the reading |
| left-lease | keep-alives, leases and the session's dues | 2,457 / 676 / 795 | one writer of a link's due (S1R-9) landed after the reading |
| left-scouting | scouting, and the walk of the host's interfaces | 6,242 / 0 / 6,315 | SW2 and B1b2 landed after the reading; read again in section 4, 2,636 / 0 / 2,646 |
| left-heap | dynamic memory | 3,069 / 1,134 / 1,365 | the no-heap images link none of it; what an image of the default build needs of it is unread |
| left-text | locators, endpoints and addresses as text | 6,317 / 2,628 / 3,839 | rem-E4 landed after the reading; `core::fmt` is the G1 of `docs/design/api-one-body-per-job.md` 3.6; read again in section 4, the whole family 3,133 / -9 / 1,396 |
| left-reread | the handshake sieve, and the client's and the peer's 164 B of a group | 1,127 / 1,291 / 1,291 | sieve-W left the sieve out of the zenoh-pico preset, measured -2,018 and -2,009 |

## 4. The scouting, interface and text rows read again

The explain reports of the four cases at `8b5c98e026` (2026-12-13), wz's bytes less zenoh-pico's.
The text rows are summed over the areas, since zenoh-pico's text lies in its link layer and wz's in
the session's and the driver's, and a losing row of the one area is a winning row of the other.

| family | api | client | peer |
|---|---:|---:|---:|
| scouting | 3,541 - 2,601 = 940 | 0 - 104 = -104 | 3,874 - 2,601 = 1,273 |
| interfaces | 2,084 - 388 = 1,696 | 0 - 388 = -388 | 1,761 - 388 = 1,373 |
| text | 6,921 - 3,788 = 3,133 | 3,779 - 3,788 = -9 | 5,184 - 3,788 = 1,396 |

The client's rows are at or under zenoh-pico's, so they close with no code. Of the rest, the bodies
that held one job more than once, each read in the frames of the image, are the step text-1:

| job | where it lay | now |
|---|---|---|
| a socket address of either family | `read_socket_addr`, `socket_addr::<true>` with the IPv4 reader in each | `read_socket_addr` |
| a row's texts copied out with it | `LinkTexts::copied` read and held each end in two arms of two | the handles of the copied row named anew in one loop |
| a held text's place | made apart and moved in, by `held` | written where it lies |
| the NUL of an address's text | the slice search's word-at-a-time body | the copy's own loop |
| an empty pair of a span | told from a pair naming no key by each of seven readers | passed over by the walk of the pairs, one body in every build |
| who takes a metadata key | compared once for the band and once for the key passed over | `MetadataReader::taker` |
| a socket bound and its egress set | a link's sender, and a scout's asker once for each family | `leaving_by` |
| an answer of the interface walk kept once | one fold for each of three types, the multicast one testing twice | the question hands the fold what tells its answers apart |
| the Hello read | handed back by value, moved twice | read into the caller's view |

Measured on `c616cf4aa8`: the client -16, the pico-default image -1,152, the api image -1,680, RAM
unchanged in each; the peer is not measured. What other shapes cost: the asker's one body over the
group link's whole `Plan` was 336 larger than the two it replaced, since it carried both families'
join keys. Over the two values both senders need it is 105 smaller in the pico-default image and
even in the api one, where the egress's option lies in a joined socket's reader as well; that option
set by one body is 32 smaller in the api image and 48 larger in the other, so it is left. The walk
that passes over an empty pair, inlined in its reader in a build without groups, was 95 larger, and
is out of line in every build. A key's value read over the same walk was 37 larger and keeps its
own two cuts.

Four of the jobs left were then read against zenoh-pico 1.10.2, and three of them it does: an open's
scout ends at its first Hello (`vendor/zenoh-pico/src/session/scout.c` @
`const bool exit_on_first) {`), a scout asks by every interface of its group's family, IPv6's too
(`vendor/zenoh-pico/src/session/scout.c` @ `while (_z_udp_unicast_interface_iterator_next(&iter)) {`),
and a link's endpoint is written back for its admin space
(`vendor/zenoh-pico/src/api/admin_space.c` @ `static z_result_t _ze_admin_space_encode_link(`). The
fourth it does not: its link compares `iface` with the interfaces' names alone
(`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
`if (_z_str_eq(tmp->ifa_name, iface) == true) {`). An interface named by an address it holds is
therefore the capability `multicast-locator-keys`, off in the zenoh-pico preset and on in the
release's library. What the other three held beside their job, and two texts zenoh-pico's preset
has no use of, are the step text-2:

| job | where it lay | now |
|---|---|---|
| an interface by an address it holds | `indices_of_address_in`, in every build | `interface-by-address`, which `multicast-locator-keys` names |
| a scout's, an unpinned link's and an `iface` name's question of the walk | one visit each, and the name's index asked again | `interfaces_in` |
| a lookup's one Hello | a record of its own beside the table's marks | the marks, told to keep the first |
| the keys of a scout's locator | a walk of its own | the link's keys, by `link_config` |
| the name of a link's end that is no address | each reader of a row | `link-end-names`, which the links that name one bring |
| an endpoint's `?metadata` span | read, judged and told by every dial | `endpoint-metadata`; the zenoh-pico preset's door leaves the span out |

Measured against `7018e3b413`: the client -352, the pico-default image -2,768, the api image -4,184,
the release's library -2,960, RAM unchanged in each. The three families together
were 4,041 over zenoh-pico's in the api image before it and are 2,203 after: an estimate, each
body's bytes shared among its families as the reading above shared them, until the reports are
read again. The walk's one question is 800 of it, more than any of the texts.

What is left over zenoh-pico's is the text, about 1,150, most of it the reader of an address
(`read_socket_addr` and what it calls, about 1,050), which zenoh-pico leaves to the C library's
`getaddrinfo` for a port, a group and a scout as well as for a dial; the interfaces, about 560; and
the scout, about 500.
