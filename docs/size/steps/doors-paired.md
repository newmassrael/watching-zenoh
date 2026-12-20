# The api image's doors, each paired with zenoh-pico's door of the same name

Status: reading, 2026-12-20, lane `one-owner`. **Every figure of sections 1 to 4 is `189f264aa9`'s, not
today's.** It is the newest explain report of `pico-api-coop-nostd` there is (zenoh-pico
`6a881c21dad1`); from it to main `1974c3d434` 516 files of `crates`, `sources`, `out` and `vendor` changed.
Section 5 says how far the doors are known to have moved. No structure is chosen here.

The doors area reads wz 103,831 against zenoh-pico 62,948, +40,883 (`189f264aa9`, not today's).

## 1. By job

Each body is in the job its own name states. "Exported" is the doors' own symbols; the rest are the bodies
behind them.

| job (`189f264aa9`, not today's) | wz | exported | zenoh-pico | exported | difference |
|---|---:|---:|---:|---:|---:|
| advanced | 36,548 | 1,987 | 22,068 | 8,510 | +14,480 |
| payload+text | 12,710 | 4,605 | 3,594 | 3,408 | +9,116 |
| open+config+session | 9,536 | 1,653 | 1,100 | 1,045 | +8,436 |
| query+get+reply | 10,595 | 1,999 | 4,282 | 4,002 | +6,313 |
| put+sample+declare | 8,133 | 1,285 | 3,316 | 2,202 | +4,817 |
| engine bodies | 3,181 | 0 | 0 | 0 | +3,181 |
| other | 3,050 | 1,094 | 393 | 330 | +2,657 |
| keyexpr | 3,814 | 1,373 | 1,503 | 1,166 | +2,311 |
| scout | 2,224 | 1,305 | 770 | 758 | +1,454 |
| liveliness+cancel | 1,261 | 539 | 918 | 802 | +343 |
| closure | 102 | 0 | 155 | 155 | -53 |
| serde | 2,537 | 1,436 | 3,761 | 3,694 | -1,224 |
| connectivity+info | 5,496 | 1,983 | 9,028 | 5,824 | -3,532 |
| admin | 4,644 | 743 | 12,060 | 2,037 | -7,416 |
| sum | 103,831 | 20,002 | 62,948 | 33,933 | +40,883 |

The area counts a byte by its source file, and zenoh-pico keeps much of a door's work in `src/collections` and
`src/net`, which are other areas. So a job is read again over the whole image, wz's door crates against every
zenoh-pico body of the job's name:

| job (`189f264aa9`, not today's) | wz, whole | zenoh-pico, whole | difference |
|---|---:|---:|---:|
| advanced | 43,658 | 32,334 | **+11,324** |
| open, config, session | 14,043 | 13,029 | +1,014 |
| payload and text | 14,260 | 13,823 | +437 |
| serde | 2,636 | 3,814 | -1,178 |
| admin | 5,926 | 13,641 | -7,715 |

wz's side leaves out the engine's and the core's part of an open, so that row's difference is a lower bound.
Get, put and declare are not in the table: their work below the door is the engine's and the tables', which
other lanes own. The advanced plane is the one job whose loss is not where the bytes are counted.

## 2. By door

485 doors have one name in both images: wz 23,595, zenoh-pico 35,810, whole symbols. wz is larger in 230, by
10,858, and equal or smaller in 255, by 23,073. 63 of those wz is larger in are at most 9 bytes in zenoh-pico, a
jump to a body of another name, and hold 3,771 of the 10,858.

Every pair that differs by 100 or more:

| door (`189f264aa9`, not today's) | wz | zenoh-pico | difference |
|---|---:|---:|---:|
| `z_scout` | 1,553 | 496 | +1,057 |
| `z_declare_keyexpr` | 431 | 5 | +426 |
| `zp_start_read_task` | 410 | 23 | +387 |
| `z_bytes_to_string` | 456 | 119 | +337 |
| `z_keyexpr_is_canon` | 348 | 14 | +334 |
| `z_encoding_from_substr` | 377 | 50 | +327 |
| `z_encoding_to_string` | 580 | 291 | +289 |
| `z_config_clone` | 264 | 5 | +259 |
| `ze_deserializer_deserialize_sequence_length` | 256 | 5 | +251 |
| `zp_config_insert` | 193 | 9 | +184 |
| `z_keyexpr_clone` | 187 | 5 | +182 |
| `ze_declare_background_advanced_subscriber` | 220 | 55 | +165 |
| `ze_advanced_publisher_id` | 187 | 28 | +159 |
| `z_query_accepts_replies` | 153 | 17 | +136 |
| `ze_advanced_subscriber_id` | 158 | 28 | +130 |
| `z_hello_locators` | 144 | 15 | +129 |
| `z_bytes_reader_seek` | 132 | 5 | +127 |
| `ze_serializer_serialize_buf` | 175 | 50 | +125 |
| `z_encoding_equals` | 145 | 21 | +124 |
| `z_condvar_init` | 116 | 5 | +111 |
| `z_bytes_to_slice` | 146 | 36 | +110 |
| `z_bytes_get_contiguous_view` | 195 | 86 | +109 |
| `ze_advanced_publisher_declare_matching_listener` | 145 | 37 | +108 |
| `z_bytes_reader_read` | 113 | 5 | +108 |
| `z_bytes_writer_append` | 110 | 5 | +105 |
| `z_info_zid` | 120 | 18 | +102 |
| `z_string_array_take_from_loaned` | 116 | 16 | +100 |
| `ze_serialize_int16` | 23 | 123 | -100 |
| `ze_serialize_int8` | 23 | 123 | -100 |
| `ze_serialize_uint16` | 23 | 123 | -100 |
| `ze_serialize_uint8` | 23 | 123 | -100 |
| `ze_advanced_subscriber_take` | 10 | 110 | -100 |
| `ze_serialize_int32` | 22 | 123 | -101 |
| `ze_serialize_int64` | 20 | 123 | -103 |
| `z_put` | 71 | 181 | -110 |
| `z_publisher_declare_matching_listener` | 131 | 246 | -115 |
| `ze_serialize_float` | 24 | 139 | -115 |
| `ze_serialize_double` | 21 | 139 | -118 |
| `z_querier_declare_matching_listener` | 126 | 246 | -120 |
| `ze_serialize_buf` | 5 | 125 | -120 |
| `ze_serialize_substr` | 5 | 125 | -120 |
| `ze_internal_advanced_subscriber_null` | 10 | 137 | -127 |
| `z_querier_take` | 10 | 140 | -130 |
| `ze_deserializer_deserialize_slice` | 18 | 151 | -133 |
| `ze_deserialize_int64` | 10 | 157 | -147 |
| `z_declare_publisher` | 27 | 178 | -151 |
| `z_keyexpr_from_substr_autocanonize` | 16 | 169 | -153 |
| `z_declare_queryable` | 27 | 181 | -154 |
| `z_queryable_id` | 14 | 173 | -159 |
| `z_sample_take` | 10 | 171 | -161 |
| `z_declare_subscriber` | 27 | 190 | -163 |
| `z_liveliness_declare_subscriber` | 27 | 207 | -180 |
| `z_undeclare_link_events_listener` | 27 | 207 | -180 |
| `z_query_reply_err` | 28 | 214 | -186 |
| `z_reply_take` | 10 | 200 | -190 |
| `z_declare_querier` | 27 | 237 | -210 |
| `z_query_reply_del` | 28 | 246 | -218 |
| `z_info_links` | 683 | 935 | -252 |
| `z_query_reply` | 26 | 278 | -252 |
| `z_get_with_parameters_substr` | 79 | 335 | -256 |
| `z_queryable_keyexpr` | 28 | 285 | -257 |
| `z_query_take_from_loaned` | 29 | 393 | -364 |
| `ze_advanced_publisher_delete` | 66 | 435 | -369 |
| `ze_advanced_publisher_put` | 60 | 451 | -391 |
| `ze_advanced_subscriber_detect_publishers` | 19 | 435 | -416 |
| `ze_advanced_subscriber_declare_sample_miss_listener` | 16 | 490 | -474 |
| `z_querier_get_with_parameters_substr` | 64 | 615 | -551 |
| `zp_stop_admin_space` | 96 | 754 | -658 |
| `zp_start_admin_space` | 871 | 1,789 | -918 |
| `z_declare_transport_events_listener` | 26 | 1,882 | -1,856 |
| `ze_declare_advanced_publisher` | 688 | 2,591 | -1,903 |
| `z_declare_link_events_listener` | 26 | 2,213 | -2,187 |
| `ze_declare_advanced_subscriber` | 5 | 3,190 | -3,185 |
| the other 412 | 12,540 | 12,283 | +257 |

## 3. By cause

wz: every line the report places in a source file of the area (100,486 of the 103,831), by the text of the line
and the function it is in. zenoh-pico: the lines of its api sources (63,345), its ownership, defaults and
closures by the door's name. A line whose text tests a pointer or answers an argument error counts as a check.

| cause (`189f264aa9`, not today's) | wz | bodies | zenoh-pico |
|---|---:|---:|---:|
| an argument or a NULL checked | 3,864 | 274 | 4,995 |
| the call guard and the in-callback mark (`ffi`) | 2,533 | 107 | 0 |
| owned, moved, loaned: take, drop, null, check, clone | 3,801 | 184 | 5,126 |
| option defaults, options read | 1,306 | 44 | 625, the defaults alone |
| closures and channel handlers | 2,344 | 42 | 429, its channels in `collections` |
| text, config, constants | 6,412 | 88 | not separated |
| the door's own work | 80,226 | 561 | 52,170, text with it |

Doors only wz has: 5, 366 bytes (`zext_session_set_history_queryables`, `zext_advanced_subscriber_get_losses`, `zext_session_set_history_clock`, `zext_version_info`, `z_scout_options_default`).
Of the area's bytes 25,317 are the language runtime's, inlined into the bodies above.

Checks, ownership and defaults together are 8,971 against 10,746: no cause of a door's form
explains the loss. The guard is the one zenoh-pico does not pay.

## 4. The largest bundle: the advanced plane, by job

Whole symbols, by name. The split is a reading of names, good to a few hundred bytes a row.

| job (`189f264aa9`, not today's) | wz | zenoh-pico | difference |
|---|---:|---:|---:|
| the publisher | 8,777 | 4,894 | +3,883 |
| samples, the walk and the held store | 11,644 | 7,978 | +3,666 |
| the cache and its time ranges | 8,204 | 4,767 | +3,437 |
| a subscriber declared | 5,386 | 3,245 | +2,141 |
| publishers detected, sources kept | 2,968 | 2,263 | +705 |
| let go of | 2,737 | 2,579 | +158 |
| misses told | 1,378 | 1,253 | +125 |
| history and recovery asked | 2,564 | 5,355 | -2,791 |
| sum | 43,658 | 32,334 | +11,324 |

Landed already, not to be repeated: ADV-1 to ADV-3 (`adv-doors.md` 4), BW-1 to BW-4 (`byte-writer-loop.md`), KF-1
to KF-6 (`key-form.md`), KH-1. D3-left is folded. Not started: WS-4, the advanced entities as rows of the session's
tables, its estimate 1,000 to 2,100.

Two bodies of the bundle, `send_on_advanced` (2,132) and `walk_machine` (2,282), are closed to this lane by the
coordinator.

## 5. How far the doors moved since

By the symbol receipts that exist; nothing was built for this. The newest commit under `1974c3d434` with an api
receipt is `a0a2b343dd`. Names are compared without their type arguments, code symbols only.

| job, door crates, whole symbols | `189f264aa9` | `a0a2b343dd` | moved |
|---|---:|---:|---:|
| advanced | 43,658 | 43,839 | +181 |
| payload+text | 14,260 | 12,959 | -1,301 |
| open+config+session | 14,043 | 13,099 | -944 |
| query+get+reply | 12,826 | 12,114 | -712 |
| put+sample+declare | 9,418 | 8,716 | -702 |
| connectivity+info | 7,193 | 7,281 | +88 |
| other | 7,116 | 6,930 | -186 |
| admin | 5,926 | 5,886 | -40 |
| keyexpr | 5,369 | 4,317 | -1,052 |
| scout | 2,957 | 3,117 | +160 |
| serde | 2,636 | 2,894 | +258 |
| liveliness+cancel | 1,398 | 1,472 | +74 |
| closure | 102 | 155 | +53 |
| sum | 126,902 | 122,779 | -4,123 |

From `a0a2b343dd` to `1974c3d434` no door source changed but a generated revision, and the pdef receipts of the two
read the door crates at 62,933 and 62,942. The api area table of `1974c3d434` itself is not measured.
