# One session's making, opening and config (replacement ONE, the session's steps 5 to 8)

Status: closed, 2026-12-20. Kind: **structural replacement ONE**, the row `ONE-session`. Steps 1 to
5 and 7 are its rows `ONE-session-1` to `-5` and `-7`; step 6 is not done and step 8 is left to the
row `cfg-L1`. What it took, what is left and what it missed is section 6. Cell: `open-close` of `pico-api-coop-nostd`,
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
| every session of one shape, its region a constant of the build (`1e1ff3c4cb`, over the one before) | api **-3,712** more, 2,464 of it rodata; nostd **-1,120** more | not taken: it reserves 179,904 B for every session (section 4, step 6) |
| probe A, the same one shape over step 5 as written | nostd **-240**, pdef **-240**, api **-3,328** more | not taken, for the same reservation |
| probe B, one chunk for each face (`42547a93b4`) | nostd **-240**, api **-1,416** more | under half of what step 6 was to take; section 4 |
| `OpenReading` folded into the open's body, over step 7 (`4a4e76b427`) | nostd **+384**, pdef **+368**, api **+48** | the struct holds the values once; without it each is held over the calls between |

So taking the three values out of the middle is no win: the cost is not the move.

Do not measure these again: the last three lost by their own figures. Probe B is a measure of
bytes alone and its image is not to be run: its reservation is summed without the strides and the
chunks its offsets read, so its offsets pass its block. pdef does not compile in it, ship was not
built, and what a session would reserve in that form was not measured.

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

### Step 6: one shape (not done)

It was to delete `RegionKind`, `REGION_KINDS`, `KIND_PLACES`, `region_kind`, `region_place`, the six shapes
of the kinds, `preset_layouts`, `PRESET_REGIONS` and `TransportRows::laid`.

What a session reserves today, by its kind: a client 61,488 B, one that looks its node up 64,784,
dialled peers 134,128, a listener 155,648 to 157,664, a group 76,960. One shape that holds them all
reserves 179,904. Two forms were read:

- *One region for every kind.* Not taken. A Windows host commits the larger block, and that the rows
  no session uses are never resident is said by a comment in the code and was not measured.
- *One chunk for each face*, as zenoh-pico has one peer node. Taken. A client takes the first part
  alone, every offset is a constant and the reservation stays as it is. It changes the order of every
  table, and its size was not measured.

The second form was probed first (section 2, probe B) and takes 1,416 B of api, under half of the
3,712 the step was to take, so the step is not done. The face's row keeps its shape, and the link's
and the drive's lanes change it as they need.

### Step 7: one reading of the endpoints

A group is a listen text like another, so its `Vec`, `String` and `GroupJoin` go (402 B, and two
blocks of the heap at each open). An address is judged and counted once, as it is written into its
row (about half of 398 + 302 + 51). `OpenReading` goes (409). Estimate: about 1,200 B of api.

Done: the group's text is lent from the config to the one body that reads it into its row, and the
door judges, views and counts each address it dials in one pass. Kept: `OpenReading` (section 2),
and the judgement of every text before the open takes its block. One pass that read, judged and
wrote each text was built and taken back: it refused a text that has no row with the block already
taken, and an open's refusal takes nothing. Measured: the register's row `ONE-session-7`.

### Step 8: the engine's fields read off the config (left to `cfg-L1`)

The copies `engine_of` writes would be read where the session keeps its config. They are 500 B of
api; what their readers would take in place of them was not read, so that is no estimate of a gain.
The row `cfg-L1` holds the same work, one session config the runtime holds.

## 5. What is left after them

The api does not reach zenoh-pico's open by these steps. The bodies that make a handle for each
table (1,166 + 567) and the writes of the fields stay: they are the third cause, and no structure
here removes it.

## 6. The replacement closed

Bytes of flash by `scripts/size-verdict.sh`, each step's as its register row states them. RAM is +0
in every one. The `ship` image's profile stated its limits at run time when step 4 was measured.

| step | what went | nostd | pdef | api | ship |
|---|---|---:|---:|---:|---:|
| 1 | `SessionTail`, `give_back_session_place`, `let_go_session_hold`, `session_let_go`, `session_count`, `count_at`, `HeldPlace::write_beside`, `CClosure::count_in`, `CClosure.released` | -264 | -248 | -824 | -1,508 |
| 2 | `DirectFace::let_go_owned`, `DirectFace::let_go_receive` | -128 | -532 | -176 | +52 |
| 3 | `WireZid`, `WireZid::trimmed`, `SessionZid::as_field`, `ConfiguredZid::wire_zid` | -480 | -640 | -528 | -740 |
| 4 | `GetTables`, `EntityRows::NONE`, the `tables` of `ArenaRegion`, `OpenRegion` and `ArenaPlan`, `SessionRows::kind_rows`, the `runtime_bytes` of `ShapeRegion` and `OpenFrom` | -272 | -1,696 | -1,424 | +508 |
| 5 | `SessionPlan`, `plan_session`, `lay_region_plan`, `admit_shape`, `admit_limits`, `admit_region`, `ArenaRegion::lay_out_on`, `OpenRegion`, `RegionSet::admitted`, `LimitsDifferFromBuild` | -1,224 | -1,104 | -976 | -1,136 |
| 6 | nothing: not done | | | | |
| 7 | the group's `Vec` and `String` in `CoopConfig` (two blocks of the heap at each open), `TransportState::plan_group`, both `plan_group` of the engine, `stated_dials`, `opens`, the second judgement of each connect address | -236 | -528 | -384 | -144 |
| **sum** | | **-2,604** | **-4,748** | **-4,312** | **-2,968** |

The sum adds steps measured on different mains: it is not one verdict.

| | first target (`one-owner.md` 5.2) | taken | short |
|---|---:|---:|---:|
| `pico-api-coop-nostd` (api) | 10,857 | 4,312 | 6,545 |
| `pico-client-coop-nostd` (nostd) | 3,636 | 2,604 | 1,032 |
| `pico-peer-coop` | 2,371 | not measured by the verdict | unknown |

Why it fell short:

- The target and the steps' estimates were the bytes of the bodies to delete. They did not take off
  the bodies that stand in for them. Step 7 shows it: `settle_groups` lost 457 B and the rows' maker
  gained 339 for the same reading.
- Step 6's 3,712 B were measured in a form that reserves more for every session; the form that
  does not takes 1,416.
- The third cause of section 1.4, a handle made for each table, is not touched by any step.

A target is written from here on as the bytes of the bodies deleted less those of the bodies that
stand in for them, both named.

What stands of the old path:

| what | why it stands |
|---|---|
| `place_session`, `Session::assemble`, `Session::close`, `PicoSessionHandle`, the engine's `Session` fields | the first list of deletes named them; they are the one body of their work now, and hold less, but none is gone |
| `RegionKind`, `REGION_KINDS`, `KIND_PLACES`, `preset_layouts`, `PRESET_REGIONS` (1,968 B of rodata in api), `TransportRows::laid` | step 6, not done |
| the config's fields copied by `engine_of` | the row `cfg-L1` |
| `OpenReading` | its folding grows the image (section 2) |
| the other holders of a session's state | `fact_owner_gate --entities` reads the session RED: 24 holders, its owner one of them, and the same 24 before step 7 |
| the refusals 3, 5 and 7 of section 3, asked at run time | ruled to move into the build; not written |
| the open's large values made in a frame and moved | the rows `OP-S1` to `OP-S3`, stack steps (`open-placement.md` 5) |

Branches of this replacement that are not landed and are to be abandoned:

| branch | reason |
|---|---|
| `one-thread-final-1220` (`5b263d69d9`) | the lost Final it looked for is closed on main, where the policy's tests hold it |
| `fix-one-thread-tests-1220` (`0e1784e48c`) | `5be8866638` makes the same repair on main |
