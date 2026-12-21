# One declaration body

Status: in progress, 2026-12-21.

Replacement `ONE-decl-body`. Declaring an entity passes three bodies in wz, and each describes the row to the next: the C door,
the engine's `Session::declare_row`, the tables' `SessionTables::declare`. zenoh-pico fills one row
in one body per kind. This note reads both, measures each, names the bodies kept and deleted, and
gives the targets. Steps 1, 2, 2b, 3 and 3b are done and section 5 states their measures; step 4 is
not started.
It follows `docs/size/steps/one-declaration-table.md`,
`docs/size/steps/one-decl-entry.md` and `docs/design/one-decl-layer.md`, whose findings it uses
and does not repeat.

Bytes are nostd / api. wz's are the size receipts of the tree c4455685e7; zenoh-pico's are the
explain report of 88695c4b12, every area counted. Instructions are callgrind counts of one
declaration and its undeclaration (runs of 2,000 and 12,000 subtracted), of the tree 7a25ccfdda,
in the form whose capabilities are zenoh-pico's.

## 1. What each kind costs

Bytes a kind has alone, then the bodies every kind passes:

| kind | wz | zenoh-pico | wz bodies |
|---|---:|---:|---|
| publisher | 1,998 / 2,002 | 2,343 / 2,523 | the doors (`z_declare_publisher`, `PlainPublisher::declare`, `declare_publisher_into`) 1,351 / 1,347; `declare_filtered`, `filter_schema`, `door_entity` 647 / 655 |
| subscriber | 2,366 / 3,041 | 1,564 / 1,599 | the doors 756 / 829; the listener's row 1,610 / 2,212 |
| queryable | - / the same row | - / 1,498 | a door of 27 |
| querier | - / 1,090 | - / 535 | `declare_querier_into` 1,063; the publisher's filter row |
| token | - / the same row | - / 868 | a door of 27 |
| liveliness subscriber | - / the same row | - / 1,036 | a door of 27 |
| matching listener | 1,433 / 1,810 | 680 / 960 | `Session::declare_matching` 651 / 757, `read_matching` 295, the doors |
| key expression | 1,596 / 1,662 | 1,972 / 2,018 | `z_declare_keyexpr`, `keeping`, `made_of`, `acquire_keyexpr_on_links`, `Session::key` |
| every kind | 9,459 / 11,205 | the key's 1,972 / 2,018, counted above | `declare_row` 1,247 / 2,529; `SessionTables::declare` 3,284 / 3,427; the key step 2,920 / 2,941; the row's word 801 / 659; the name told 845 / 1,113; the prologue 362 / 536 |

The kinds alone are not what loses: the publisher's is smaller than zenoh-pico's. The bodies every
kind passes are.

### 1.1 What `SessionTables::declare` does

Its bytes by the source line's function, read when it was 4,555 (nostd):

| job | bytes |
|---|---:|
| the key step, inlined (`own_key::declare` 626, `row_keys` 173, its lines of no function 249, `kept_name` 156, `retraction` 127, the finds and the holds' forms) | 1,698 |
| room, admission and the slot (`admit_if` 372, the insert 195, the row written 185, the slot's bounds) | 1,077 |
| the write filter's row (`put_filter` 408, its schema, its QoS bits) | 620 |
| the listener's row (`declare_listener_on` 203, `put_entity`, its facts) | 291 |
| of no line, or the rest of the files | 869 |

So it holds the key step and two row writes, one per table. zenoh-pico does the first in
`_z_register_resource_inner` (835) and each second in one push.

### 1.2 Instructions

| operation | wz | zenoh-pico |
|---|---:|---:|
| subscriber, declared and undeclared | 17,426 | 12,853 |
| publisher | 13,211 | 10,291 |
| queryable | 18,050 | 12,489 |

By what the subscriber's are for:

| job | wz | zenoh-pico |
|---|---:|---:|
| the doors 339, the engine 538, the tables 4,508, the messages made 3,583 | 8,968 | 3,190 |
| the allocator, the mutexes, the copies | 1,111 | 4,179 |
| sending four messages 6,150, the turn and its locks 1,196 | 7,346 | 5,484 |

Functions with the most, per subscriber (calls in brackets):

| wz | instructions | zenoh-pico | instructions |
|---|---:|---|---:|
| `at_once::tell_rows` (2) | 562 | `_z_register_subscriber` (1) | 129 |
| `locate_row` (23) | 529 | `_z_slist_drop_filter` (4) | 184 |
| `next_row` (17) | 443 | `_z_undeclare_subscriber` (1) | 96 |
| `declare_row` (1) | 343 | `_z_register_resource_inner` (1) | 88 |
| `find_row` (14) | 308 | `_z_register_subscription` (1) | 86 |
| `SessionTables::declare` (1) | 295 | `_z_keyexpr_declare_prefix` (1) | 68 |
| `SessionTables::undeclare` (1) | 281 | `_z_declare_resource` (1) | 63 |
| `publish_verdicts_at` (2) | 262 | `_z_n_msg_make_declare` (4) | 64 |
| `entity_as` (3) | 198 | | |
| `admit_key` (1) | 165 | | |
| `write_listener` (1) | 162 | | |
| `admit_listener` (1) | 159 | | |
| `declare_keyexpr_on` (1) | 138 | | |

Without the sending, wz spends 10,079 and zenoh-pico 7,369: 2,710 more. One declaration and its
undeclaration find a row by its handle 14 times and step 12 times through the tables' rows to find
what to tell: 1,280 in `locate_row`, `next_row` and `find_row` alone, before their callers' own.
They exist because each body hands the next a handle, not the row; section 7 names each.

## 2. zenoh-pico, line by line

| step | body | bytes | what it does |
|---|---|---:|---|
| entity | `_z_register_subscriber`, `vendor/zenoh-pico/src/net/primitives.c` @ `_z_subscription_t s = {0};` | 618 | fills one row on its stack: id, callback, origin |
| key | `_z_keyexpr_declare_prefix`, `vendor/zenoh-pico/src/session/keyexpr.c` @ `_Z_RETURN_IF_ERR(_z_string_copy(&out->_inner._keyexpr, &keyexpr->_keyexpr));` | 416 | writes the key into that row, and the declaration of its prefix |
| key | `_z_register_resource_inner`, `vendor/zenoh-pico/src/session/resource.c` @ `_z_resource_t *res = _z_get_resource_by_key_inner(*resources, &new_key);` | 835 | one find by the key: counted once more, or pushed; answers the id alone |
| key | `_z_declare_resource`, `vendor/zenoh-pico/src/net/primitives.c` @ `_z_declaration_t declaration = _z_make_decl_keyexpr(*out_id, &expr);` | 273 | tells it; a refused send unregisters it |
| row | `_z_register_subscription`, `vendor/zenoh-pico/src/session/subscription.c` @ `zn->_subscriptions = _z_subscription_rc_slist_push_empty(zn->_subscriptions);` | 570 / 605 | the row pushed under the lock that also says whether the session is open |
| tell | `vendor/zenoh-pico/src/net/primitives.c` @ `_z_declaration_t declaration = _z_make_decl_subscriber(&wire_expr, s._id);` | in 618 | the message made of the row in hand; a refused send unregisters the row |
| publisher | `_z_declare_publisher`, `vendor/zenoh-pico/src/net/primitives.c` @ `publisher->_congestion_control = congestion_control;` | 266 | the settings written once, into the caller's block |
| filter | `_z_write_filter_create`, `vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = WRITE_FILTER_ACTIVE;` | 1,001 / 1,142 | the filter's row, then its Interest |
| interest | `_z_add_interest` and `_z_register_interest` | 901 / 937 | the Interest's row pushed, the Interest sent, what is already declared replayed |

Nothing is answered but an id, no row is found again to be told, and no value describes a row
before the row.

## 3. wz, what is written more than once

| what | written in, before step 1 | after step 1 | after step 2 |
|---|---|---|---|
| the settings of a publisher | the options, `QosLevels`, `PublisherBits`, `plain_levels`, `FilterFacts` | the options, `QosLevels`, `PublisherBits` (the row's word), `FilterFacts` (the row) | the same |
| what is declared | `EntityOrder`, `DeclareRequest` or `FilteredRequest`, `RowOrder`, `RowAsk`, `RowFacts` or `FilterAsk`, then the row | `RowAsk`, `RowFacts` or `FilterAsk`, then the row | the same |
| how the key is named | `KeyStated`, `DeclareOrder`, `Step`, `KeyForm`, `OwnDeclaration`, `EntityKey`, then the row | the same | `KeyStated`, one statement since step 2b, `OwnCut`, `KeyForm` with its `OwnDeclaration`, `EntityKey`, then the row |
| what was declared | `Made`, `DeclaredEntity`, `Declared`, `DeclaredFiltered`, `KeyTold`, though the row keeps it all | `Made`, `DeclaredEntity`, `Declared`, `KeyTold` | `Made`, `DeclaredEntity`, `Declared` |
| the program's handle | `EntityHandle`, `PlainPublisher` in `PublisherHandle`, `QuerierHandle` | `EntityHandle` | the same |

## 4. The bodies kept

As many as zenoh-pico has for the job, and each exists today.

| kept | zenoh-pico's | what it takes in |
|---|---|---|
| `pico::door::declare` with its table of kinds | `z_declare_*`, `_z_declare_*` | reads the options into the row's ask (`RowAsk`) at once; the prologue; writes `EntityHandle` |
| `Session::declare_row` | `_z_register_subscriber` | the lock, the key, the row, the telling, the one take-back (`undo`) |
| `SessionTables::declare_keyexpr_on` | `_z_register_resource_inner`, `_z_keyexpr_declare_prefix` | the prefix cut, one find, the hold; answers the row |
| `SessionTables::write_listener`, for every row that keeps a callback | `_z_register_subscription` | room, id, slot, the row |
| `SessionTables::put_filter`, for the write filter's row | the push of `_z_register_interest` | room, id, slot, the row |
| `SessionTables::declared_as` | `_z_make_decl_*` | reads the row handed to it, not a handle |

The row stands in one table: the key's in the key expressions', an entity's in the entities', a
filter's in the filters'. No column of one is kept in another or in an answer.

## 5. The bodies deleted

| step | bodies | bytes |
|---|---|---:|
| 1, the doors | `PlainPublisher::declare` 733, `declare_publisher_into` 0 / 287, `declare_querier_into` 0 / 1,063, `door::declare_entity` 612 / 0, `door_entity` 117, `Session::declare_entity` 183 / 204, `Session::declare_filtered` 391 / 384; `PublisherHandle`, `PlainPublisher`, `QuerierHandle`, `Filtered`, `DeclareRequest`, `FilteredRequest`, `EntityOrder`, `DeclaredFiltered`, `RowOrder` | 2,036 / 2,788 |
| 2, the declaration, as it was planned | `SessionTables::declare` 3,284 / 3,427, `name_key` 233, `declare_own` 228 / 231, `DeclareOrder::new` 277, `admit_key` 572, `admit_listener` 883 / 1,280, `number_and_hold` 45, `give_back` 40 / 43, `keyexpr_row_by_id` 115; `KeyStated`, `DeclareOrder`, `Step`, `Made`, `KeyTold`, `RowFacts`, `FilterAsk`, `OwnDeclaration` | 5,677 / 6,223 |
| 2, what it deleted | `admit_listener` 883, `DeclareOrder::new` 277, `name_key` 227, `tell_keys` 186, `number_and_hold` 45, `give_back` 40; `DeclareOrder`, `Step`, `KeyTold`, `KeyedRow`, `Declaring`, `EntityPlace`, `SubscriberPlace`, `KeyAdmitted` | 1,658 on nostd |
| 3, the undeclaration, as it was planned | `undeclare_entity_as` 99, `release_keyexpr` of the engine 201 / 224, `let_go_of_keyexpr` 86 / 89, `tell_gone` 318 / 658, `tell_key_gone` 48 / 83; `RowGone`, `KeyexprGone`, `Undone` | 752 / 1,153 |
| 3, what it deleted | `tell_gone` 318 / 658, `release_keyexpr` of the engine 201 / 224 and of the tables 202 / 202, `RawSlots::remove` 116 / 116, `undo_named` 101 / 110, `wire_form` 68 / 68, `Core::pin` 51 / 51, `join_entity` 0 / 47; the engine's `RowGone` | 1,057 / 1,476 |
| 4, the telling | the walk of `at_once::tell_rows` at a declaration: the row just written is told from where it stands; the replay keeps the walk | instructions alone |

### 5.1 Step 1, measured

The whole step, e5f68c8d78 against main 16efe94ab8 (`scripts/size-verdict.sh`):

| image | flash | RAM |
|---|---:|---:|
| nostd | -1,392 | 0 |
| pdef | -2,792 | 0 |
| api | -2,160 | 0 |
| ship | -2,256 | 0 |

No image holds a body of row 1 but `door::declare_entity`, which stays as `door::declare`'s one way
to a row, and `Session::declare_row` is 410 / 726 smaller, its answers
and its requests gone. `EntityOrder` with `OrderKind` was a wrapper of `ListenerAsk` and a copy of
it by kind; the door's ask is now the engine's. What grew, nostd / api:

| body | bytes | why |
|---|---:|---|
| `door::declare_entity` (in `door::declare` on api) | +673 / +490 | moved: the prologue, the handle and the refusal of `z_declare_publisher` (503 smaller on nostd), `declare_publisher_into` and `declare_querier_into`, once for every kind |
| `publisher_asks` | +382 / +389 | moved: the options read, from `PlainPublisher::declare` |
| `querier_asks` | - / +443 | moved: the options read, from `declare_querier_into` (1,062) |
| `declare_publisher_part` | - / +461 | spread: `door::declare_by` is compiled into it, into `door::declare` and into the advanced subscriber's entities. Step 2 pays it: the key step `declare_by` states (`KeyStated`) goes |

### 5.2 Step 2, measured

Steps 1 and 2 together, 50d5e13e14 against main 8b63f26613 (`scripts/size-verdict.sh`), and step 2
alone, that less section 5.1's:

| image | both | step 2 | RAM |
|---|---:|---:|---:|
| nostd | -1,724 | -332 | 0 |
| pdef | -2,828 | -36 | 0 |
| api | -2,396 | -236 | 0 |
| ship | -2,564 | -308 | 0 |

Step 2 was to delete 2,800 on nostd or be read again. It did not: 332. The six bodies of the row
above are gone and no second way stands beside the one that is left, but their work went into the
bodies that stayed. On nostd, step 1 against step 2:

| body | step 1 | step 2 |
|---|---:|---:|
| `SessionTables::declare` | 3,199 | 3,208 |
| `write_listener` | 506 | 1,112 |
| `admit_key` | 517 | 678 |
| `Session::declare_row` | 837 | 1,275 |
| `Session::declare_matching` | 651 | 806 |
| `acquire_keyexpr_on_links` | 241 | 292 |

### 5.3 Step 2b, measured

What section 6 read after step 2: a listener's row and a write filter's each decided their bound,
their slot and their key's admission. `SessionTables::admit` decides them once for both, and each
row's body writes what it alone keeps. The key's statement had a second form, for a key its caller
names. `declare` is one body out of line and reads the statement through a reference, so the arms of a
form no door of an image makes stay in that image: the compiler sees no more than its tag in memory.
That form is the first one with nothing of the key covered by a declaration of its own, so it went,
with the own declaration a wire key could state and the hold it could hand, which no door named.

f4f88eec49 against main 1bbd4f667f, which holds step 2 (`scripts/size-verdict.sh`). The one admission
alone is -252 on nostd, the one statement -224 and the wire key's own declaration -208; the other
three images were measured with all three in:

| image | step 2b | RAM |
|---|---:|---:|
| nostd | -684 | 0 |
| pdef | -832 | 0 |
| api | -704 | 0 |
| ship | -560 | 0 |

By body, e989e7b947 against step 2's 261e91557d:

| body | nostd, step 2 | nostd, 2b | api, step 2 | api, 2b |
|---|---:|---:|---:|---:|
| `SessionTables::declare` | 3,208 | 2,438 | 3,494 | 2,633 |
| `write_listener` | 1,112 | 653 | 1,536 | 717 |
| `admit_key`, in `admit` now | 678 | - | 678 | - |
| `SessionTables::admit` | - | 1,471 | - | 1,944 |

zenoh-pico writes the two rows apart and is small: `_z_register_subscription` 570 / 605 and
`_z_write_filter_create` 1,001 / 1,142 each push a node on a list and copy a value that is ready. The
key and the id are made before them, and no room is the failure of the one allocation they share. wz
decides a bound and takes a slot, which is why one body for both is smaller here and would not be there.

### 5.4 Step 3, measured

An undeclaration found its row three times: `join_entity` to join its calls, `SessionTables::undeclare`
again to take it off, and its key's row by `release_keyexpr`. zenoh-pico finds the row once by its id
and takes it off the list it walks. `SessionTables::undeclare` now takes one entry of the row, checks
the word's generation on it, joins the row's calls there (`RowGone::joined`), and takes one entry of
the key's row, which names the retraction and gives the hold back (`give_back_hold`). The engine's
`undo` is the one body that tells a row's going; `tell_gone` and `undo_named` were it twice.
`an_undeclaration_finds_its_row_once_and_its_key_once` counts two looks for every kind, and one for
a word of another generation, which is refused.

3a19477866 against main 081f9042d0, which holds step 2b (`scripts/size-verdict.sh`):

| image | step 3 | RAM |
|---|---:|---:|
| nostd | -20 | 0 |
| pdef | +88 | 0 |
| api | -68 | 0 |
| ship | +80 | 0 |

By body, nostd / api: `SessionTables::undeclare` +544 / +620 and the engine's `undo` +154 / +612 took
the bodies of section 5's row; `give_back_hold` +145 / +145, `wire_form_under` +111 / +111 and
`let_go_of_keyexpr` +81 / +81 are the key's one entry, read where the row is. pdef grows by the
engine's `undo` (+570 against `tell_gone` -602 and `undo_named` -105) and `declare_row` (+140): its
tables are `OnUse`, whose entry is wider.

**What step 1 left.** `declare_publisher_part` grew by 461 on api with step 1: `door::declare_by` was
compiled into it, into `door::declare` and into the advanced subscriber's parts. Step 3 keeps
`declare_by` out of line where an advanced publisher declares by it, and the publisher's ask is one
body (`publisher_ask`), its word made by each door. On api: the part -80, `publisher_asks` -81,
`declare_advanced_in` -155, `detect_publishers_on` -43, `publisher_ask` +86, `declare_by` +24: -249
of the 461. zenoh-pico declares the advanced publisher's own publisher and its heartbeat's by
`z_declare_publisher` (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
`_Z_RETURN_IF_ERR(z_declare_publisher(zs, &pub->_val._publisher, keyexpr, &opt.publisher_options));`),
so it has no part. wz's parts take the set of the publisher's own row of the closed key set, whatever
their own rows name, which `an_advanced_publisher_and_every_part_of_it_take_the_set_of_its_own_row`
holds; the publisher's door reads the row of the key it is handed. So the part goes only with a
decision on that rule.

### 5.5 Step 3b, measured

The rule stays: the parts follow the set of the publisher's own row, so a heartbeat goes on the
links its data goes on. The publisher's door is one body below the reading of its arguments
(`door::declare_read`), handed the session, the key and the set; the door hands it the set its key's
row names, and an advanced publisher hands it the set it took for its own key, for its own publisher
and its heartbeat's. The heartbeat's options are made as zenoh-pico makes them and read by that body,
so its levels and its congestion are read once. `declare_publisher_part` is the call of that body
and no second one.

A row of the one table of entities held its ask's facts copied field by field into fields of its
own. It keeps the ask's facts whole now (`SubscriberRow::stated`); its kind is read off its
callback, and its links are handed beside the facts.

a53dd3948e against main 081f9042d0, steps 3 and 3b (`scripts/size-verdict.sh`), and 3b alone
against 3a19477866:

| image | steps 3 and 3b | 3b alone | RAM |
|---|---:|---:|---:|
| nostd | -292 | -272 | 0 |
| pdef | -136 | -224 | 0 |
| api | -180 | -112 | 0 |
| ship | -144 | -224 | 0 |

On api, against main: `door::declare` -493 and `door::declare_read` +648, the part -279 (178 left,
the body's call), `declare_advanced_in` -157, `detect_publishers_on` -43, `declare_by` +24: -300
of step 1's 461. On nostd the declaration's take -175 and `door::declare_entity` -98.

## 6. Targets

Each target is an estimate, not a measurement. The bodies of section 1 but the key expression's
and the matching listener's doors:

| group | now | zenoh-pico | target | why larger |
|---|---:|---:|---:|---|
| the doors and the prologue | 3,299 / 4,945 | 817 / 2,136 | 1,300 / 2,000 | one door refuses what its options state and the build does not honour |
| `declare_row` | 1,247 / 2,529 | 1,274 / 3,245 | 1,900 / 3,000 | every kind in one body; the features' tails of api |
| the key | 2,920 / 2,941 | 2,092 / 2,138 | 1,500 | - |
| the rows, `SessionTables::declare` in them | 4,711 / 5,435 | 1,816 / 2,521 | 1,500 / 1,900 | - |
| the name told, the row's word | 1,646 / 1,772 | 1,111 / 1,159 | 1,100 | - |
| sum | 13,823 / 17,622 | 7,110 / 11,199 | 7,300 / 9,500 | |
| the undeclaration | 3,649 / 5,194 | 2,467 / 4,320 | 2,500 / 3,600 | a row's calls are joined |

Instructions of a subscriber: the tables from 4,508 to 2,800 (one find of the key, one of the row,
and the undeclaration's one of each), the messages made from 3,583 to 3,000 by step 4; the whole
from 17,426 to about 15,100, still over zenoh-pico's 12,853. The four sends and the turn (7,346)
are the link lane's, and no target of this note counts them.

The decoding of a peer's Declare (`lend_view::<DeclareView>`, 4,052 on nostd of e5f68c8d78) reads
what a peer declared and is no body of a declaration made here. It is in no row above and no target
counts it.

**What step 2 says against this.** The values went and the work moved. A value between two bodies
costs the lines that make and match it, and those are few; what is left is what each body decides:
the kind's bound, the slot, the key's admission, the refusal and the give-back. Step 2 took
`DeclareOrder`, `Step`, `KeyTold` and the traits of the rows out and gave back most of their bytes
in `write_listener` and in the engine. So the targets of this section for the key and the rows are
not reached by taking more values out. They are reached only where a decision is made once in place
of twice. The row of a listener and the row of a write filter each decided their bound, their slot and
their admission: step 2b makes them one (section 5.3).

**Why steps 1 and 2 missed the 2,800.** The estimate counted the bodies of row 2 as deleted, 5,677 on
nostd, and left out the body that takes their place. `SessionTables::declare` was 3,284 of them, and it
is that body: every kind's key, gate, number, row and give-back is decided in it, so it stayed at
3,208. `admit_key` stayed too, since a key is held and numbered once for every row, and grew by 161
with the row it is handed. `admit_listener` (883) went and `write_listener` took 606 of it. The telling
and the refusal that `tell_keys` and `DeclareOrder` held went to `Session::declare_row`, 438 larger. So
1,658 of bodies went and about 1,400 came back where the same decisions are made, and 332 is what the
values alone had cost.

**What the earlier steps say against this.** Moving the telling into the tables grew nostd by 480,
and the duplicate lines inside the five bodies summed to 1,300 to 2,550, not 10,000
(`docs/size/steps/one-declaration-table.md` section 5). So the target is not reached by folding
bodies into one another. It is reached only if the values of section 3 go, because a body that
fills a row in place has no line that builds, matches or copies them. Step 2 is the test of it: it
was measured on nostd when it compiled and deleted 332, less than half its estimate (2,800), so this
note was read again before step 3: the paragraph above is that reading.

## 7. Every find of a row, and the one kept

zenoh-pico finds once on a declaration, the resource by its key (`vendor/zenoh-pico/src/session/resource.c`
@ `_z_resource_t *res = _z_get_resource_by_key_inner(*resources, &new_key);`), and once on an
undeclaration, the row by its id (`vendor/zenoh-pico/src/net/primitives.c` @
`_z_subscription_rc_t s = _z_get_subscription_by_id(zn, _Z_SUBSCRIBER_KIND_SUBSCRIBER, sub->_entity_id);`);
taking a row off its list walks that list again. wz's subscriber, counted on the run of section 1.2.
A find reads a row by its handle (`find_row`); a step is one `next_row` of a walk:

| on | where | finds | steps | kept |
|---|---|---:|---:|---|
| declaration | `declare_keyexpr_on`: the key among the declared ones | 0 | 1 | yes, the one find |
| declaration | `keyexpr_row_by_id` from `declare_keyexpr_on`: whether the new id is taken | 0 | 1 | where ids are shared or wrapped |
| declaration | `declare_own`: the row just made, for its stage and the outbound gate | 2 | 0 | gone, step 2 |
| declaration | `keyexpr_row_at` from `SessionTables::declare` and `tell_keyexpr` (4 calls) | 2 | 0 | gone, step 2 |
| declaration | `admit_key`: the declaration the entity's key is named by | 1 | 0 | gone, step 2, where it is the entity's own |
| declaration | `admit_listener`: the rows of the kind counted against its bound | 0 | 1 | a count kept beside the bound, if it costs no RAM; else the walk |
| declaration | `announce_key` and `declared_as` from it: the key's row, to tell it | 2 | 0 | no |
| declaration | `tell_groups_declared` and `declared_as` from it: the entity's row, to tell it | 2 | 0 | no |
| declaration | `at_once::tell_rows` (2 calls): every table's rows, to find the one to tell | 0 | 12 | no, the row is in hand |
| declaration | `door::declare`: the row's word made, read back, its key lent | 1 | 0 | no, the row lends as it is written |
| undeclaration | `join_entity`: the row, to join its calls | 1 | 0 | gone, step 3: joined on the row's one entry |
| undeclaration | `SessionTables::undeclare`: the row again, then its declaration's | 2 | 0 | one each, step 3 |
| undeclaration | `release_keyexpr`: the key's row | 1 | 0 | gone, step 3: the key's one entry gives the hold back |
| both | `publish_verdicts_at`: the filters' rows | 0 | 2 | yes, where a verdict may move |
| sum | | 14 | 17 | declaration 1, undeclaration 2 |

A publisher makes 15 finds, with `listener_on` and the filter's row in place of the entity's. A
queryable makes 20: three more in `entity_as`, and one more each in `keyexpr_row_at`, `admit_key`
and `wire_form`, all of the declaration its key is named by.

The turns beside them, per subscriber: `RawLock::lock` 14 (`Session::live` 5,
`dispatch_network_message_in` 4, `send_change` 3, `declare_row` and `undeclare_row_as` 1 each),
and no clock read of wz's own. A build whose turn the program does not drive reads more of both; those
are the turn's, not this replacement's. Of the five `live`, the door's two (the key lent, the row
checked to stand) go with the finds they guard.

**The rule of step 2.** `declare_keyexpr_on` answers where the row it found or made lies, with the hold
it took, and `admit_key` reads the row there. `tell_keyexpr` looks for a row only where a session
tells a key with its first entity. So the tables' declaration finds the key's declaration once, by the
key, for every kind, and nothing by a handle; `a_declaration_finds_the_declaration_of_its_key_once`
counts it. A key declared for the first time also asks whether the id it takes is free, the second row
of the table. An entity announced on a declaration its caller holds still finds that one by its handle.

The finds of the engine's telling and of the door are step 4's. The undeclaration's are step 3's,
whose test counts them: the program's handle keeps the row's word, and the undeclaration's one find
turns it into the row; one more finds the key's row, which names the retraction and is given back.

## 8. Capabilities

Lines bound to a capability move with their `cfg` and are not deleted: sets of links,
`key-set-closed`, `declaration-aggregation`, `router`, `liveliness-to-self`,
`link-history-gate`, `shared-key-ids`, retired keys and their eviction, `publisher-settings`.

## 9. Order and tests

Each step lands as it is ready, with every test green. Step 2 is held by
`a_key_step_evicts_a_retired_declaration_only_on_a_full_table`,
`a_refused_declaration_spends_no_id_and_keeps_no_key`,
`a_refused_id_retires_a_revived_declaration_again` and
`a_refusal_fails_a_declaration_whole_in_a_clients_session_alone`; step 1 by the doors' declaration
tests of `wz-capi-pico`; step 3 by `an_undeclaration_finds_its_row_once_and_its_key_once`,
`an_undeclaration_joins_a_row_whose_call_runs` and the undeclaration tests of `engine`.
