# One session's making, opening and config (replacement ONE, the session's steps 5 to 8)

Status: design, 2026-12-20, branch `one-session-5-1220`. Kind: **structural replacement ONE**, the
row `ONE-session`; steps 1 to 4 are its rows `ONE-session-1` to `-4`, step 5 is written
(`ONE-session-5`), steps 6 to 8 are not. Cell: `open-close` of `pico-api-coop-nostd`,
`pico-client-coop-nostd` and `pico-peer-coop`. The parent note is `one-owner.md`, sections 6.2 and
6.3; this one holds the readings by line, the probes that lost with the ones that won, the steps and
what an open still refuses.

Bytes are written api / nostd. The wz side is the explain's line table at main `88695c4b12`, the
zenoh-pico side the same explain's (pin `6a881c21dad1`), and a probe's is the flash of the size
verdict against the tip the probe stood on. An estimate is called one.

## 1. The reading by line

### 1.1 `place_session`: 5,677 / 1,996

zenoh-pico does the same in `_z_open` 691 and `z_open` 611.

| job | B | where zenoh-pico does it |
|---|---:|---|
| the config written as 45 values | 1,003 / 569 | nowhere: the map is moved whole (`src/api/api.c`:947-955), the rest are `#define`s |
| no line: the frame, registers put down | 921 / 88 | the line table divides it no further; it comes of tens of values held over calls |
| the texts read: mode, timeouts, flags | 650 / 229 | `src/net/session.c`:117-131, 420-432 |
| the kind chosen, the faces counted, the region's place | 428 / 46 | nowhere: one session struct, its transport a union (`include/zenoh-pico/transport/transport.h`:253-263) |
| `OpenReading` packed, unpacked and dropped | 409 / 192 | nowhere |
| a group made a `Vec`, a `String` and a `GroupJoin` | 402 / 0 | nowhere: a group is one listen text (`_z_open_inner`) |
| the addresses judged before the open | 398 / 101 | once, where a link is opened (`src/link/link.c`) |
| the scout's three settings | 343 / 0 | `src/net/session.c`:53-65 |
| the addresses and the udp ones counted | 302 / 187 | `src/net/session.c`:92-96 reads the vector's length alone |
| the pool's row and its lock | 270 / 290 | one `z_malloc` (`src/api/api.c`:896) |
| the handle made | 241 / 98 | one count for the session (`src/api/api.c`, about line 910) |
| the links' maker | 130 / 117 | nowhere: the transport's type is none |
| the zid; the drive; the rest | 76, 5, 99 / 8, 0, 71 | `src/api/api.c`:889 |

### 1.2 `assemble`: 5,313 / 2,745

zenoh-pico's is `_z_session_init`, 683.

| job | B | where zenoh-pico does it |
|---|---:|---|
| the bodies that make each part in place: the face table, the links' supervision, the queries' plane, the ABI's places | 1,166 / 662 | a `NULL` for each list |
| the tables laid: offsets and counts read off the plan, a handle written for each | 934 / 409 | nowhere: a row is allocated later |
| no line | 728 / 356 | |
| the fields written | 725 / 327 | the body of `_z_session_init` |
| the shape counted again and compared with the region | 548 / 380 | nowhere |
| `Lent`, `EngineParts` and the arguments packed and unpacked | 382 / 99 | nowhere |
| the waits' room taken of the heap | 205 / 47 | nowhere |
| the zid and the entropy | 169 / 112 | `src/api/api.c`:889 |
| the drops of the refusals | 161 / 150 | one `z_free` (`src/api/api.c`:904) |
| the config judged; the texts judged; the block taken; the rest | 160, 51, 75, 9 / 60, 84, 59, 0 | |

### 1.3 `engine_of`: 1,076 / 442

| job | B | where zenoh-pico does it |
|---|---:|---|
| the bodies that make the reader, the places, the delivery and four locks | 567 / 274 | four mutexes (`src/session/utils.c`:62-76) |
| the config copied once more into the engine's fields | 500 / 168 | nowhere: the map or a `#define` where it is used |

### 1.4 The three causes

The gap of about 9,400 B has three causes.

1. **Several shapes**, so an open counts, chooses and compares: the 428, most of the 934, the 548,
   and outside these bodies the region's admission 191, `TransportRows::laid` 559 and the regions'
   table, 2,304 B of rodata.
2. **The same thing done twice**: the group's text, the addresses judged and then the texts judged,
   the counting, the engine's 500 B of copied fields.
3. **A handle for each table**: the bodies that make the parts.

## 2. The probes

None of these branches is sent or landed. A probe that lost is here so it is not measured again.

| probe | result | reading |
|---|---|---|
| the door writes `CoopConfig` once, in place in the block; `OpenInput` and the arguments gone (`be2e59be55`) | api **+387** | `place_session` +587, `assemble` +55, a new drop 92, the block's taking -71. The move is not the cost: the config crosses by a pointer into the door's frame already, with one `memcpy` (18 B). A block taken first gives the door the drops of its refusals and wide offsets |
| four texts read where they are used, the engine holding the text: the two open timeouts and the two exits on failure (`f4fd099b21`) | nostd **+128**, api **+448** | they are read after the open too, from several places. zenoh-pico does not read these four at each use either: `_z_open` reads them once into locals |
| `engine_of` folded into `assemble`, `EngineParts` gone (`d634419f59`) | api **+7**, nostd **-25** | |
| eighteen values of the config made constants (`3b7a94c235`) | api **+8** | other bodies are unrolled further |
| the engine trusts the region the door names and counts no shape (`7a0cecce00`) | api **-720**, nostd **-472** | step 5 |
| every session of one shape, its region a constant of the build (`1e1ff3c4cb`, over the one before) | api **-3,712** more, 2,464 of it rodata; nostd **-1,120** more | step 6, not in this form: section 4 |

So taking the three values out of the middle is no win: the cost is not the move.

## 3. What an open refuses that zenoh-pico does not

zenoh-pico refuses, as wz does, a mode, a zid, two listens, a timeout's value, a flag's value and
want of memory. These wz refuses beside them, with the ruling of the coordinating session.

| | the refusal | ruling |
|---|---|---|
| 1 | an address longer than `MAX_LOCATOR_LEN` | stays: the contract of a fixed limit, asked once at the open, by name |
| 2 | more endpoints than the role has rows | stays, the same; step 5 names it (`MAX_STATIC_CONNECT`) |
| 3 | a limit past the ceiling of the build's faces or handshakes | what the build knows becomes an assertion of the build; a limit the program states is asked once |
| 4 | a region whose shape or limits are not the build's | gone in step 5 |
| 5 | a block with no room for a look's or a face's rows | an assertion of the build |
| 6 | no entropy | stays. zenoh-pico does not look at the result; a failed open is better than one under a weak zid |
| 7 | sequence widths that disagree, a second group, a group beside links | only in a build one of whose doors can make the input; none in an image of the pico doors alone |
| 8 | the engine's rows or the process's pool full | stays |

## 4. The steps

### Step 5: the region the door names is trusted

The door makes the config and names the region of its kind in the same place, so the two are one
statement. The open takes the region and counts nothing. A build that opens on one stack of links
names its regions by the type of its open, so their counts are read as constants.

Deleted: `SessionPlan` and `plan_session`, `lay_region_plan`, `admit_shape`, `admit_limits`,
`admit_region`, `ArenaRegion::lay_out_on` and `admit`, `OpenRegion` with its fields and readers,
`OpenRegions`' limits, `ShapeRegion`'s shape, `RegionSet::admitted`, `dials`, `links_of`,
`handles_of`, `links_for`, and the refusal `LimitsDifferFromBuild`. What the program alone knows is
still asked: the endpoints it lists against the role's rows, and the length of the credentials it
presents against the region's slots. A debug build stops at a region that holds fewer handles than
its config's links.

Measured: the register's row `ONE-session-5`.

### Step 6: one shape

Deletes `RegionKind`, `REGION_KINDS`, `KIND_PLACES`, `region_kind`, `region_place`, the six shapes
of the kinds, `preset_layouts`, `PRESET_REGIONS` and `TransportRows::laid`.

What a session reserves today, by its kind: a client 61,488 B, one that looks its node up 64,784,
dialled peers 134,128, a listener 155,648 to 157,664, a group 76,960. One shape that holds them all
reserves 179,904. Two forms were read:

- *One region for every kind.* Not taken. A Windows host commits the larger block, and that the rows
  no session uses are never resident is said by a comment in the code and was not measured.
- *One chunk for each face*, as zenoh-pico has one peer node. Taken. A client takes the first part
  alone, every offset is a constant and the reservation stays as it is. It changes the order of every
  table, and its size was not measured.

So it begins with a probe of the second form, of its bytes and of its reservation. Under half of
-3,712 the step stops and is read again. A face's row is also the link's and the drive's lanes', so
no shape of the row is committed before the coordinating session orders the three.

### Step 7: one reading of the endpoints

A group is a listen text like another, so its `Vec`, `String` and `GroupJoin` go (402 B, and two
blocks of the heap at each open). An address is judged and counted once, as it is written into its
row (about half of 398 + 302 + 51). `OpenReading` goes (409). Estimate: about 1,200 B of api. The
group's locator is step 5 of `group-by-the-links-bodies.md` as well: what that lane has deleted
leaves this step.

### Step 8: the engine's fields read off the config

The copies `engine_of` writes are read where the session keeps its config. Estimate: under 500 B of
api.

## 5. What is left after them

The api does not reach zenoh-pico's open by these steps. The bodies that make a handle for each
table (1,166 + 567) and the writes of the fields stay: they are the third cause, and no structure
here removes it.
