# zenoh-ext over the zenoh crate, on the session's own engine

Status: design, 2026-12-07, on `1ed5a3dede`. The coordinator's decision of 2026-12-07 on the first
row of the cooperative sessions run's refusals (`docs/design/tokio-engine-exit.md`, T9, the table
"What the cooperative sessions run refuses"): wz ships a crate under upstream's name `zenoh-ext` that
hosts `wz-ext-pubsub` over the zenoh crate (`wz-zenoh`), and the demo's `advanced_publish` and
`advanced_subscribe` roles are written over it, so the row "the role is written over the port, its
entity carried by the zenoh crate's cooperative arm" can go. It is row 23 of section 3.8 of that note.
The steps are: (1) this note, (2) the publisher, (3) the subscriber, (4) the demo's two roles. Nothing
here was built or run; every fact is read from the tree at the base, cited where it lies, and upstream
is the pinned 1.10.2 checkout.

## 1. What decides the shape

- **The zenoh crate's session is an engine of the port on both arms.** The tokio arm reaches its
  registry as the port's engine, `state.shared.as_engine()` (`crates/wz-zenoh/src/api/session.rs:879`,
  `:924`), an `Arc<wz_capi_port::PortEngine>` (`crates/wz-capi-core/src/engine_port.rs:42`); its
  router arm the same (`crates/wz-capi-core/src/drive/router_node/engine.rs:325`). The cooperative arm
  holds a `wz_capi_coop::EngineHold<CoopEngine<host::Links, host::Clock>>`
  (`crates/wz-zenoh/src/api/session/coop_engine.rs:498`).
- **The zenoh-c ABI already hosts both advanced entities on exactly these two holders.** Its tokio
  engine is `Arc<PortEngine>` (`crates/wz-capi-c/src/session/tokio_engine.rs:28-31`), its cooperative
  one `wz_capi_coop::EngineHold<Engine>` (`crates/wz-capi-c/src/session/coop_engine.rs:483`); the
  subscriber is `EngineSubscriber<EngineHold>` (`crates/wz-capi-c/src/advanced.rs:1350`), the
  publisher's entities are declared by `CPlane` (`crates/wz-capi-c/src/advanced_plane.rs:49-276`).
- **The subscriber's host is written over `SessionApi` alone** (`wz_ext_pubsub::advanced_subscriber::host`,
  2,075 lines: the declaration order, the gets and their ends, the two periodic jobs, the teardown), and
  the cooperative engine names it in every build (`crates/wz-capi-coop/Cargo.toml:1179`).
- **The cache answers in the port's shapes:** `CacheStore::query_handler` is a
  `Fn(&QueryRef, &mut dyn ReplyOut)` (`crates/wz-ext-pubsub/src/advanced_cache.rs:696`), which the
  engine's queryable row calls as `CPlane` declares it.
- **Upstream's zenoh-ext is written over the zenoh API** and reads the plain builders' fields
  (`zenoh-ext/src/advanced_publisher.rs` @
  `pub(crate) fn new(builder: PublisherBuilder<'a, 'b>) -> AdvancedPublisherBuilder<'a, 'b, 'c> {`, `zenoh-ext/src/advanced_subscriber.rs` @
  `pub(crate) fn new(builder: SubscriberBuilder<'a, 'b, Handler>) -> Self {`). The zenoh
  crate makes those fields public under `internal` as upstream does
  (`crates/wz-zenoh/src/api/builders/publisher.rs:385`, `crates/wz-zenoh/src/api/builders/subscriber.rs:51`).

## 2. The subscriber's host is not detached from the port

The question was how to detach the subscriber's host from `SessionApi` so that two hosts share one
rule. Section 1 answers it without a detachment: the zenoh crate's session is a `SessionApi` engine
on both of its arms, so `zenoh-ext` asks the session for its engine through one internal seam
(section 3) and runs the host the pico and zenoh-c ABIs run. One host, three doors (the pico ABI, the
zenoh-c ABI, the Rust API), and no second copy of anything. When the narrower trait of the host lands
(`docs/design/u1-one-session-core.md`, step P2), `zenoh-ext` follows with no change of its own,
because it names the host and not the trait.

Two other shapes were read and not taken:

- **A third host of the machine over the zenoh API's public entities.** The machine and the plans are
  shared already (`wz_ext_pubsub::advanced_subscriber::{state, plans}`), but the host's 2,075 lines of
  orchestration would be written a third time beside the port's and the tokio runtime's
  (`crates/wz-runtime-tokio/src/advanced_subscriber.rs`), which is the copy the decision forbids.
- **Upstream's own zenoh-ext over the zenoh crate.** It builds over the family and is measured so by
  Z8b (`docs/zenoh-api-on-the-engine.md:1253-1290`), which stays the oracle. As the product it would be a
  second set of rules beside `wz-ext-pubsub`, which the C ABIs read.

## 3. The seam in the zenoh crate

A hidden module, `zenoh::internal::advanced_host`, under `internal` and a new feature
`advanced-host`, with what `zenoh-ext` cannot reach through the public API:

- `pub type EngineHold`: the holder of this build's engine, `Arc<PortEngine>` on the tokio engine and
  the cooperative engine's `EngineHold` on the other. One type per build, because a build runs one
  engine (`crates/wz-zenoh/Cargo.toml:50-53`).
- `pub struct SessionHost`, made by `SessionHost::of(&Session) -> ZResult<SessionHost>` and refused
  for a session that is closed: the session's engine (`engine()`), the zid it stamps with (`zid()`)
  and its node clock, lent for one use (`clock() -> NodeHlcRef<'_>`), which the publisher's block
  stamps by (`PublisherBlock::put_with`). On the tokio engine a session runs on the registry or, as
  a router or a peer others route through, on the node (`Engine::Router`); both lend themselves as
  the port's engine (`SharedSession::as_engine`, `RouterState::as_engine`) with the clock they keep,
  as the zenoh-c ABI hosts its advanced entities on either. A peer that listens runs on the node
  outside the crate's own unit tests, so the crate's integration tests run on it.
- `stamps_of`, `encoding_hint`, `engine_priority`, `engine_congestion`: the readings between the
  crate's types and the engine's that a hosted put and a cache's configuration need, the ones
  `port_glue` makes for the session's own publications.
- `SessionHost::sample_reader() -> SampleReader`, whose `sample_of(&SampleRef<'_>) -> ZResult<Sample>`
  is the conversion the crate's own subscribers deliver with (`port_glue::sample_of`), the session's
  record on an instrumented sample included; it holds nothing of the engine, so the callback the
  engine keeps may hold it. `entity_global_id` reads the engine's identity of an entity into this
  crate's, and `engine_locality` an origin. These came with step (3).
- `hosted_subscriber(&WeakSession, &EntityGlobalId, KeyExpr<'static>, retract) -> Subscriber<()>`:
  a subscriber of the zenoh crate that stands for an entity hosted on the session and is undeclared
  by the host's retraction where the session's own would run (`SubscriberInner::retraction`). It is
  what `AdvancedSubscriber::undeclare` resolves through, so that it returns the type upstream's
  does, its plain subscriber's `SubscriberUndeclaration<()>`
  (`zenoh-ext/src/advanced_subscriber.rs` @ `pub fn undeclare(self) -> SubscriberUndeclaration<()> {`):
  the plain subscription is the host's, so the zenoh crate has no subscriber of its own to
  undeclare there. Dropped unresolved it undeclares, as a subscriber does.

`advanced-host` turns on `internal` and, on the engine the build takes, what the zenoh-c ABI's
`advanced` turns on for it (`crates/wz-capi-c/Cargo.toml:330-356`): the engine's `advanced`, its
requesting end (`query`) and, on the cooperative engine, its periodic jobs (`ticker`).
`coop_engine.rs` gains one accessor of its engine's holder, which lends its clock too, and nothing else: rows 2
and 13 of section 3.8 edit that file.

## 4. The crate

- `crates/wz-zenoh-ext`, package `zenoh-ext` 1.10.2, library `zenoh_ext`, a member of the
  workspace. Its public items reproduce upstream's names and documentation, so it is licensed as the
  family is, `EPL-2.0 OR Apache-2.0`, each file with upstream's notice and the statement of what changed
  (`THIRD_PARTY.md:288-300`); it is added to that section's list of crates.
- Features as upstream's (`zenoh-ext/Cargo.toml`: `default = ["zenoh/default"]`, `internal`,
  `unstable`). `unstable` turns on `zenoh/unstable`, `zenoh/internal`, `zenoh/advanced-host` and
  `wz-ext-pubsub` with the features the zenoh-c ABI's `advanced` names for its publisher:
  `publisher-host` (which brings `advanced-publisher` and `ext-pubsub-sample-miss-detection`),
  `contract-zenoh`, `number-after-time`; and for its subscriber `engine-host`,
  `periodic-jobs-per-source` (one job for each source, upstream's) and `advanced-retention` (the
  sweep upstream's retention period sets). It also takes two crates upstream's manifest names, for
  the entities of section 5.5: `futures`, whose stream and sink `SubscriberForward`'s `Output`
  is typed in (`zenoh-ext/src/subscriber_ext.rs` @
  `type Output =`), and tokio's `select!`, which the publication
  cache's task waits with (`zenoh-ext/src/publication_cache.rs` @
  `tokio::select! {`). Without `unstable` the crate
  has of section 5's items only the serialization, as upstream's has (`zenoh-ext/src/lib.rs` @
  `mod serialization;`,
  `zenoh-ext/src/lib.rs` @
  `pub use crate::serialization::{`), and `VarInt` with `internal` (`zenoh-ext/src/lib.rs` @
  `pub use crate::serialization::VarInt;`).
- The facade names it in the family's list of `wz/Cargo.toml` (optional, by path), in
  `api-compat-rust`, and in a feature of its own that a build with `zenoh-engine-coop` takes
  (`zenoh-ext-advanced`); it is re-exported as `wz::zenoh_family::zenoh_ext`.
- It is not put in Z8b's map of the family (`scripts/lib/z8_upstream_suite.py`), which goes on
  building upstream's zenoh-ext against the family. It is a member of
  `scripts/lib/rust_api_surface.py`'s `MEMBERS`, held to upstream's `default` and `unstable`
  surfaces: no line upstream has not, and the lines of the items section 5 leaves out counted as
  its ratchet.

## 5. The API, against upstream 1.10.2

Carried (all `unstable`, as upstream's):

| upstream item | where upstream has it | here |
|---|---|---|
| `CacheConfig`, `RepliesConfig` | `zenoh-ext/src/advanced_cache.rs` @ `pub struct CacheConfig {`, `zenoh-ext/src/advanced_cache.rs` @ `pub struct RepliesConfig {` | upstream's builders over `wz-ext-pubsub`'s `CacheConfig` and `RepliesConfig` |
| `MissDetectionConfig` | `zenoh-ext/src/advanced_publisher.rs` @ `pub struct MissDetectionConfig {` | over `wz-ext-pubsub`'s |
| `AdvancedPublisherBuilder` and its setters | `zenoh-ext/src/advanced_publisher.rs` @ `pub struct AdvancedPublisherBuilder<'a, 'b, 'c> {` | made from a `PublisherBuilder` as upstream's `new` (`zenoh-ext/src/advanced_publisher.rs` @ `pub(crate) fn new(builder: PublisherBuilder<'a, 'b>) -> AdvancedPublisherBuilder<'a, 'b, 'c> {`) |
| `AdvancedPublisher`: `id`, `key_expr`, `encoding`, `congestion_control`, `priority`, `put`, `delete`, `matching_status`, `matching_listener`, `undeclare` | `zenoh-ext/src/advanced_publisher.rs` @ `pub struct AdvancedPublisher<'a> {`, `:568`, `:610`, `:650`, `:680`, `:702` | section 5.1 |
| `AdvancedPublicationBuilder`, `AdvancedPublisherPutBuilder`, `AdvancedPublisherDeleteBuilder` | `zenoh-ext/src/advanced_publisher.rs` @ `pub type AdvancedPublisherPutBuilder<'a> = AdvancedPublicationBuilder<'a, PublicationBuilderPut>;`, `:720` | encoding, attachment, timestamp setters as upstream's |
| `AdvancedPublisherBuilderExt` on `PublisherBuilder` | `zenoh-ext/src/publisher_ext.rs` @ `pub trait AdvancedPublisherBuilderExt<'a, 'b, 'c> {` | the same four methods |
| `HistoryConfig`, `RecoveryConfig<CONFIGURED>` | `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct HistoryConfig {`, `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct RecoveryConfig<const CONFIGURED: bool = true> {` | upstream's builders over `wz-ext-pubsub`'s options |
| `AdvancedSubscriberBuilder` and its setters, `callback`, `callback_mut`, `with`, `background` | `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct AdvancedSubscriberBuilder<'a, 'b, 'c, Handler, const BACKGROUND: bool = false> {` | section 5.2 |
| `AdvancedSubscriber`: `id`, `key_expr`, `handler`, `handler_mut`, `sample_miss_listener`, `detect_publishers`, `undeclare`, `set_background`, `Deref` to its receiver | `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct AdvancedSubscriber<Receiver> {`, `:1455`, `:1467`, `:1477`, `:1496` | section 5.2; `undeclare` returns upstream's `SubscriberUndeclaration<()>` (section 3) |
| `Miss`, `SampleMissListener`, `SampleMissListenerBuilder`, `SampleMissHandlerUndeclaration` | `zenoh-ext/src/advanced_subscriber.rs` @ `pub struct Miss {`, `:1693`, `:1818`, `:1772` | over the host's miss listeners |
| `AdvancedSubscriberBuilderExt` on `SubscriberBuilder` | `zenoh-ext/src/subscriber_ext.rs` @ `pub trait AdvancedSubscriberBuilderExt<'a, 'b, 'c, Handler> {` | the same four methods |
| `PublicationCacheBuilder`, `PublicationCache`, `SessionExt` on `Session` | `zenoh-ext/src/publication_cache.rs` @ `pub struct PublicationCacheBuilder<'a, 'b, 'c, const BACKGROUND: bool = false> {`, `:198`, `zenoh-ext/src/session_ext.rs` @ `pub trait SessionExt {` | upstream's files over the zenoh crate's session API (section 5.5) |
| `KeySpace`, `UserSpace`, `LivelinessSpace`, `QueryingSubscriberBuilder`, `FetchingSubscriberBuilder`, `FetchingSubscriber`, `ExtractSample` | `zenoh-ext/src/querying_subscriber.rs` @ `pub enum KeySpace {`, `:49`, `:63`, `:78`, `:491`, `:850`, `:1201` | upstream's file, unchanged (section 5.5) |
| `SubscriberBuilderExt` on `SubscriberBuilder` and on `LivelinessSubscriberBuilder`, `SubscriberForward` on a `Subscriber` of a FIFO channel | `zenoh-ext/src/subscriber_ext.rs` @ `pub trait SubscriberBuilderExt<'a, 'b, Handler> {`, `:162`, `:304`, `:34` | upstream's file (section 5.5) |

Carried in every build, as upstream's (`zenoh-ext/src/lib.rs` @ `pub use crate::serialization::{`):

| upstream item | where upstream has it | here |
|---|---|---|
| `z_serialize`, `z_deserialize`, `Serialize`, `Deserialize`, `ZSerializer`, `ZDeserializer`, `ZReadIter`, `ZDeserializeError`; `VarInt` with `internal` | `zenoh-ext/src/serialization.rs` @ `pub fn z_serialize<T: Serialize + ?Sized>(t: &T) -> ZBytes {`, `:152`, `:47`, `:92`, `:178`, `:245`, `:282`, `:28`, `:577` | upstream's file over the zenoh crate's `ZBytesWriter` and `ZBytesReader`, the same bytes (section 5.4) |

The group, carried (all `unstable`, as upstream's):

| upstream item | where upstream has it | here |
|---|---|---|
| `Member`, `MemberLiveliness` and the builders of a member | `zenoh-ext/src/group.rs` @ `pub struct Member {`, `:94`, `:111` | upstream's items; a member's record on the wire is the session core's (`wz_session_core::group_membership`), its priority kept out of it as upstream's `#[serde(skip)]` keeps it |
| `GroupEvent`, `JoinEvent`, `LeaveEvent`, `LeaseExpiredEvent`, `NewLeaderEvent` | `zenoh-ext/src/group.rs` @ `pub enum GroupEvent {`, `:46` | upstream's items, read off the events of the hosted group |
| `Group`: `join`, `subscribe`, `group_id`, `local_member_id`, `view`, `wait_for_view_size`, `size`, `leader` | `zenoh-ext/src/group.rs` @ `pub struct Group {`, `:368` | the group the C ABIs join over the session's engine (`wz_ext_pubsub::group::HostedGroup`): its event subscriber, its member's queryable, its beacon and its watchdog are the engine's entities and jobs, where upstream runs four tasks of its own over the session's API; `wait_for_view_size` waits on a thread of the blocking pool, so the caller's task holds no worker; the events of a receiver the program dropped go nowhere, where upstream's task panics |

The crate's ratchet in `scripts/lib/rust_api_surface.py` is 0 on every arm: every line of
upstream's surface is the crate's, and the crate has no line upstream has not. A line of upstream's
`unstable` surface is the preset's contract, whether or not upstream deprecates the item it
describes.

### 5.1 The publisher

The plain publisher is the zenoh API's own `Publisher`, declared from the builder's fields as
upstream declares it (`zenoh-ext/src/advanced_publisher.rs` @
`.declare_publisher(key_expr.clone())`), so its id, its QoS (the
`qos/publication` overwrite included), its matching and its undeclaration are the publisher's, and the
entity id the block stamps is the publisher's (`zenoh-ext/src/advanced_publisher.rs` @
`let id = publisher.id();`).
`PublisherPlan` refuses what it refuses before anything is declared; `PublisherBlock` numbers, stamps and
keeps each sample, and the sample goes out through the publisher's put with the block's source info and
timestamp given to the put's builder. The cache's queryable, the `@adv` token and the beacon's job are
declared on the session's engine by the body that moves out of `CPlane`
(`crates/wz-capi-c/src/advanced_plane.rs:151-224`, `:272-302`) into `wz_ext_pubsub::advanced_publisher::host`,
generic over the engine's holder, so the zenoh-c ABI and this crate call one body. They are retracted
in the reference library's order, as `SessionPublisher` retracts them.

### 5.2 The subscriber

`EngineSubscriber<EngineHold>` on the session's engine, with the options upstream's builder states
mapped onto `AdvancedSubscriberOptions`. Each sample it delivers is converted by the seam's
`sample_of` and handed to the handler's callback, the handler made as upstream makes it
(`IntoHandler<Sample>`, `zenoh-ext/src/advanced_subscriber.rs` @
`let (callback, receiver) = conf.handler.into_handler();`). Its miss listeners are the host's,
each `Miss` given upstream's type. `detect_publishers` is the session's liveliness subscriber on the
publishers' `@adv` key, as upstream's (`zenoh-ext/src/advanced_subscriber.rs` @
`pub fn detect_publishers(&self) -> LivelinessSubscriberBuilder<'_, '_, DefaultHandler> {`).

### 5.3 Where the rules differ from upstream's

These are `wz-ext-pubsub`'s rules, which the C ABIs already ship, and two refusals of this
crate's own, the heartbeat's and the history age's:

- A sample of a publisher whose node holds no clock is stamped with the wall clock
  (`proposed_stamp`), where upstream sends it unstamped (`zenoh-ext/src/advanced_publisher.rs` @
  `if let Some(hlc) = self.publisher.session().hlc() {`):
  every sample the cache keeps is stamped.
- A timestamp set on a put's or a delete's builder is the one the sample is sent and kept with,
  as upstream's builder replaces the publisher's stamp with it
  (`zenoh-ext/src/advanced_publisher.rs` @ `builder = builder.timestamp(hlc.new_timestamp());`);
  the host hands it to the block (`AdvancedPutOptions::with_timestamp`, `PublisherBlock::delete_at`),
  and a zenoh-pico host hands none, as `ze_advanced_publisher_put` overwrites the caller's
  (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `opt.put_options.timestamp = &timestamp;`). A
  timestamp set to none sends the
  sample unstamped, as upstream's, and the cache, whose every sample is stamped, keeps it with the
  publisher's stamp, where upstream's keeps it unstamped.
- The publisher's stamp and number are taken when the put is waited on, where upstream's are taken
  when `put` makes the builder (`zenoh-ext/src/advanced_publisher.rs` @
  `seqnum.fetch_add(1, Ordering::Relaxed),`): a builder dropped unsent spends no number here, so a
  subscriber is told of no miss for a sample that was never sent.
- An entity the session's engine refuses at declaration is reported by its name ("the session's
  engine refused its liveliness token"), as the host names it, where upstream returns the error of the
  declaration that failed.
- A subscriber whose heartbeat recovery the host could not subscribe is refused, its entities
  undeclared, where the host leaves the heartbeat out and stands
  (`EngineSubscriber::heartbeat_channel_is_live`): upstream's declaration fails when its heartbeat
  subscriber's does (`zenoh-ext/src/advanced_subscriber.rs` @ `let heartbeat_sub = conf`), so a
  subscriber that stands has the channel it asked for.
- A history age below zero or not a number is refused, as a zero one is, before anything is
  declared, where upstream's builder refuses zero alone and writes any other age into its selector.
- The subscriber's query target is `All` on every get, as upstream's default
  (`zenoh-ext/src/advanced_subscriber.rs` @
  `query_target: QueryTarget::All,`); upstream has no setter of it either
  (`zenoh-ext/src/advanced_subscriber.rs` @
  `// pub fn query_target(mut self, query_target: QueryTarget) -> Self {`).

### 5.4 The serialization

Upstream's `serialization.rs` is carried as a file of this crate over the zenoh crate's
`ZBytesWriter` and `ZBytesReader`, not as a re-export of `wz_session_core::serde_codec`: upstream's
items are typed in `ZBytes` (`zenoh-ext/src/serialization.rs` @
`pub fn z_serialize<T: Serialize + ?Sized>(t: &T) -> ZBytes {`, `:249`, `:320`), and a user's
type implements upstream's traits against `ZSerializer`. The session core's codec writes the same
format into a `Vec<u8>` without the standard library, for an application of the session core; its
traits are that crate's, so the zenoh crate's `ZBytes` cannot implement them from here. The rules
under both are one: a number's bytes, a run of them, a length and a `bool` are written and read by
`wz_session_core::serde_format`, the SCE documents of the format, into `ZBytes` through a private
sink over `ZBytesWriter` and from it through a private source over `ZBytesReader`, so no public
item of upstream's gains an implementation.

The bytes are upstream's: the tests of `crates/wz-zenoh-ext/src/serialization/tests.rs` hold the
vectors of upstream's `binary_format` test (`zenoh-ext/src/serialization.rs` @
`fn binary_format() {`), the bytes
upstream's rules give for the other types, and the session core's codec writing the same bytes for
the same values. Where this file differs, a payload upstream reads to a value or an error reads to
the same one here:

- A length is written and read as unsigned LEB128 by the session core's rules, where upstream
  calls the `leb128` crate (`zenoh-ext/src/serialization.rs` @
  `leb128::write::unsigned(&mut serializer.0, self.0 as u64).unwrap();`, `:585`): the same bytes, and the
  same refusal of a tenth byte past 64 bits, without a third-party crate.
- A length that is cut short, or passes 64 bits, is refused with the reader where it was before the
  length, where upstream's has read the bytes it tried (`zenoh-ext/src/serialization.rs` @
  `let n = leb128::read::unsigned(&mut deserializer.0).or(Err(ZDeserializeError))?;`):
  intended, so the state after a failed read is the state before it, and the same refusal.
- A sequence whose count is more than the bytes left is read one element at a time, so its first
  missing element fails the read, where upstream reserves the count first
  (`zenoh-ext/src/serialization.rs` @
  `let mut vec = Vec::with_capacity(len);`) and a count from the payload panics or aborts the process.
- A `ZReadIter` dropped before its end stops at an element that fails with no byte left, where
  upstream's walks the rest of the count (`zenoh-ext/src/serialization.rs` @
  `impl<T: Deserialize> Drop for ZReadIter<'_, '_, T> {`), every element
  failing the same way.

### 5.5 The entities upstream deprecates

Upstream marks the publication cache, the querying and the fetching subscribers and the traits that
make them ``#[deprecated = "Use `AdvancedPublisher` and `AdvancedSubscriber` instead."]``
(`zenoh-ext/src/publication_cache.rs` @
`pub struct PublicationCacheBuilder<'a, 'b, 'c, const BACKGROUND: bool = false> {`, `zenoh-ext/src/querying_subscriber.rs` @
`pub enum KeySpace {`,
`zenoh-ext/src/subscriber_ext.rs` @
`pub trait SubscriberBuilderExt<'a, 'b, Handler> {`, `zenoh-ext/src/session_ext.rs` @
`fn declare_publication_cache<'a, 'b, 'c, TryIntoKeyExpr>(`) and still compiles them: a
program that names them builds against upstream with a warning, so it must build against this crate
with the same warning. They are carried with that attribute and its text.

They are not hosted on the session's engine as the advanced entities are. Upstream writes them over
the session's public API alone (a subscriber, a queryable and a task for the cache,
`zenoh-ext/src/publication_cache.rs` @
`let mut local_sub = conf`; a subscriber and a get for the subscribers,
`zenoh-ext/src/querying_subscriber.rs` @
`let subscriber = match conf.key_space.into() {`, `:328-344`), and the zenoh crate has every item
they call under the names upstream calls them by, so upstream's four files are this crate's: the
entities are what the session's subscriber, queryable and get are on whichever engine the session
runs, and no rule of them is written for an engine. The cache's task is `zenoh-task`'s
`TerminatableTask` on `zenoh-runtime`'s application runtime, as upstream's
(`zenoh-ext/src/publication_cache.rs` @ `let task = TerminatableTask::spawn(`).

`querying_subscriber.rs`, `session_ext.rs` and `subscriber_ext.rs` are upstream's text (the last
with its links naming this family's modules). `publication_cache.rs` differs in three places, none
of which changes a reply upstream's cache gives while it stands:

- A get on a wild key is met with the cache's keys as the key expressions they are held as, where
  upstream reads each back from its text through `keyexpr::from_str_unchecked`
  (`zenoh-ext/src/publication_cache.rs` @
  `if query.key_expr().intersects(unsafe{ keyexpr::from_str_unchecked(key_expr) }) {`): the same test without an `unsafe` block.
- The task ends when its subscriber's or its queryable's channel does. Upstream's task goes round
  its loop when a receive fails (`zenoh-ext/src/publication_cache.rs` @
  `sample = sub_recv.recv_async() => {`, `:316-317`), and a
  receive on a channel whose senders are gone fails at once, so a cache that outlives its session's
  callbacks turns on its runtime's thread until it is dropped.
- A cache declared in the background keeps its task. Upstream's builder drops the cache as it
  resolves (`zenoh-ext/src/publication_cache.rs` @
  `PublicationCache::new(self).map(|_| ())`), and the cache's task is one that ends when
  dropped, so upstream's subscriber and queryable stay declared with nothing reading them: the
  queryable answers every get with no sample. Here the task of a cache in the background is not
  held by a handle that ends it; it ends with its channels, as the point above has it, and the
  cache answers until its session closes, which is what the builder's `background` says it does.

Their tests: `crates/wz-zenoh-ext/tests/liveliness.rs` is upstream's `tests/liveliness.rs` (the
querying and the fetching subscriber of liveliness tokens, between two peers and through a router),
`tests/publication_cache.rs` and `tests/querying_subscriber.rs` hold the cache and the two
subscribers of publications between two sessions, which upstream has no test of, and
`src/querying_subscriber/tests.rs` the merge of what a fetch brought with what was published
meanwhile.

## 6. Steps and their tests

| step | what lands | tests |
|---|---|---|
| (2) the publisher | the seam's `EngineHold` and `SessionHost`; the publisher host moved out of `CPlane`, `wz-capi-c` calling it; the crate with section 5's publisher items | the builder's mapping onto the plan's options; on each engine, a publisher's cache answering a plain get on its `@adv` key with its samples, stamped and numbered, and its token answering a liveliness get |
| (3) the subscriber | the seam's `sample_of`; section 5's subscriber items | the options' mapping and the refusals upstream makes (a zero bound); on each engine, a late subscriber's history, and a miss told and recovered between two sessions |
| (4) the demo | `advanced_publish` and `advanced_subscribe` written over the session port and played by both engines, the row of the refusals table removed | one document key read into the same options on both engines, and the same lines |
