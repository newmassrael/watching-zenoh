// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz-ap-demo — CLI argument parsing + spec-type bundles.
//
// R285 — extracted from `main.rs` as part of Phase 1 module
// decomposition (the R281 carry). Pure code-move, no behaviour
// change. Holds:
//
//   * `Role` — `--listen` vs `--connect` discriminator;
//   * `PushOperation` — publisher_task dispatch shape (Put vs Del);
//   * `parse_pair` — argv lookup helper used by `main`;
//   * `demo_session_init_params` — role-conditional zenoh-pico
//     interop parameter block (per-role `whatami`, version,
//     resolutions, etc.);
//   * Four spec bundles (`DeclareEmitSpec`, `RemoteLogSpec`,
//     `ReplyConsumerSpec`, `QueryRoleSpec`) that ferry argv-derived
//     state from `main` into `run_demo` without inflating the
//     latter's argument list past clippy::too_many_arguments.

// R311y849 — the UNION of `parse_connect_retry`'s consumers, kept in step with
// the function's own gate below. Widening one and not the other is the same
// mistake in a smaller place: the arm compiles in and its type does not.
// R2158 (open-debt item 230) — that union became UNCONDITIONAL when the client
// `--reconnect` supervisor joined it, so the `cfg` went with the function's.
use wz::runtime_tokio::retry_period::RetryPolicy;
use wz::runtime_tokio::session_glue::{
    OsEntropy, SessionInitParams, SessionZid, SigningKey, WhatAmI,
};

/// R121f — session role select. `--listen` lands here as
/// `Acceptor`; `--connect` lands as `Initiator`. The two roles
/// drive different role-start FSM events (`InboundStart` vs
/// `OutboundStart` + `LinkOpened`) and different TCP setup
/// paths (bind+accept vs dial), but share the rest of the
/// session-FSM + outbound-publisher + inbound-subscriber wiring.
///
/// R311pw — `--reconnect` (application LIFECYCLE mode, distinct from the
/// compiled `session-reconnect` capability) rides on the `Initiator` variant
/// ONLY: zenoh-pico's `Z_FEATURE_AUTO_RECONNECT` is the CLIENT re-open path
/// (`_z_client_reopen_task_fn`), and an acceptor has no reopen-task model
/// (R311nv). Carrying the flag on the Initiator arm makes "an acceptor
/// reconnects" unrepresentable rather than a runtime guard. `reconnect = true`
/// runs the long-lived supervised lifecycle (re-dial + declaration replay on
/// link loss); `false` keeps the default round-trip-then-exit harness.
pub(crate) enum Role {
    Acceptor {
        listen: String,
        /// R311y375 — `--tls-cert <path>` / `--tls-key <path>`: the cert chain +
        /// private key PEM a `tls/...` --listen PRESENTS to a dialing peer (the
        /// accept mirror of the Initiator's `--tls-ca`, which the dialer verifies
        /// against). Feature-uniform (always parsed); `None` without the flags OR
        /// when built without the `tls` feature, in which case a `tls/...` listen
        /// surfaces the runtime's typed `Unsupported`. BOTH are required together
        /// for TLS. Read by `establish_link`'s Acceptor arm (`build_accept_config`,
        /// runner.rs); the reconnect/router paths are out of demo scope.
        tls_cert: Option<String>,
        tls_key: Option<String>,
        /// R311y401 — `--quic-cert <path>` / `--quic-key <path>`: the cert chain +
        /// private key PEM a `quic/...` --listen PRESENTS to a dialing peer (the
        /// QUIC twin of `tls_cert` / `tls_key`; SEPARATE flags because the demo builds
        /// QUIC's own server config (TLS-1.3 + ALPN hq-29) from them — the cert PEM
        /// itself is interchangeable, only the built ServerConfig differs).
        /// Feature-uniform (always parsed); `None` without the flags OR when built
        /// without the `quic` feature, in which case a `quic/...` listen surfaces the
        /// runtime's typed `Unsupported`. BOTH are required together for QUIC. Read
        /// by `establish_link`'s Acceptor arm (`build_accept_config`, runner.rs).
        quic_cert: Option<String>,
        quic_key: Option<String>,
        /// R311y505 — `--shm` on the ACCEPT side, and it is the arm that matters.
        ///
        /// zenoh sends its `Shm` challenge on the InitSyn unconditionally when the
        /// feature is built (`establishment/open.rs:152`), but on the InitAck only
        /// in REPLY to one it understood (`ext/shm.rs:455` returns `None` for an
        /// absent input). So a wz that only DIALS never receives a real zenoh
        /// `Shm` ext, and the question that matters — does wz's
        /// `peer_offered_shm` mistake zenoh's ZBuf@0x2 for its own UNIT@0x2 —
        /// stays untested. Only a wz ACCEPTOR that a zenohd dials gets that ext
        /// on the wire, and only one that OFFERS starts from `is_shm = true`, so
        /// a false positive is visible as `true` instead of `false`.
        shm: bool,
    },
    /// R311y365 — `tls_ca` is the `--tls-ca <path>` root-CA PEM a `tls/...`
    /// --connect verifies zenoh's/the peer's server cert against (server name
    /// `localhost`). ALWAYS present (feature-uniform match sites); `None` when
    /// no `--tls-ca` was given OR the demo was built without the `tls` feature,
    /// so a `tls/...` dial then surfaces the runtime's typed `Unsupported`. Only
    /// the one-shot `establish_link` reads it (the reconnect path is out of demo
    /// scope, runner.rs).
    Initiator {
        /// R2099 (open-debt item 512, the `connect/endpoints` residue) — the
        /// candidate dial LIST, in the order the document (or the argv) named
        /// them, not a single address.
        ///
        /// `connect/endpoints` is a list in every stock zenoh document, and until
        /// this round the expansion's CLIENT arm emitted `connect[0]` and dropped
        /// the rest while reporting the key APPLIED — the same half-truth item
        /// 512 measured on `listen/endpoints`, one arm over.
        ///
        /// Upstream's client walks the list: `connect_peers_single_link`
        /// (`zenoh/src/net/runtime/orchestrator.rs:346-369`) tries each endpoint
        /// and returns on the first that opens, failing only when none did
        /// ("Unable to connect to any of {:?}!"). `establish_link` does exactly
        /// that. A single-element list is the byte-identical prior behaviour.
        connect: Vec<String>,
        reconnect: bool,
        tls_ca: Option<String>,
        /// The certificate a `tls/...` --connect presents when the listener asks for one
        /// (`--tls-connect-cert`, `--tls-connect-key`). Feature-uniform; inert in a build without
        /// the `tls` feature.
        tls_connect: TlsConnectIdentity,
        /// R311y366 — the `--quic-ca <path>` root-CA PEM a `quic/...` --connect
        /// verifies the peer's server cert against (server name `localhost`), the
        /// QUIC sibling of `tls_ca`. Feature-uniform (always present on the match
        /// sites); `None` when no `--quic-ca` was given OR the demo was built
        /// without the `quic` feature, so a `quic/...` dial then surfaces the
        /// runtime's typed `Unsupported`. Read only by the one-shot
        /// `establish_link` (runner.rs).
        quic_ca: Option<String>,
        /// R311y369 — the `--namespace <prefix>` keyexpr namespace an Initiator
        /// opens its session in (`initiator_namespace`), so outbound keyexprs
        /// are prefixed `<prefix>/<key>` on the wire. Feature-uniform (always
        /// parsed); `None` without `--namespace` OR when built without the
        /// `namespace` feature, in which case the flag is inert. Applied once, on
        /// the one-shot open (runner.rs; reconnect is out of demo scope).
        namespace: Option<String>,
        /// R2087 (open-debt item 506) — `--qos` offers the QoS transport ext
        /// (UNIT ext 0x1) on the InitSyn, so a peer that also offers it
        /// negotiates the per-(priority, reliability) SN conduits.
        ///
        /// The flag itself is older than this field: it has selected the
        /// AGGREGATED (`--max-links > 1`) QoS path since R311y218. What it could
        /// not do was reach the SINGLE-link open, so `transport/unicast/qos/
        /// enabled` — a key the stock-config reader calls honoured, and expands
        /// into exactly this flag — settled into a boolean that no InitSyn ever
        /// read. Measured, both ways: the frame offered `["patch"]` whether the
        /// file said true or false, while its two siblings moved.
        ///
        /// Feature-uniform and inert-when-unbuilt on the same
        /// `runner::initiator_offer` seam as `lowlatency` / `compression`;
        /// initiator-only and one-shot-only. EXCLUSIVE with `lowlatency` —
        /// zenoh bails at `unicast/manager.rs:264` on the pair and
        /// [`TransportMode`](wz::runtime_tokio::session_open::TransportMode)
        /// cannot represent it, so `main` refuses the pair up front rather than
        /// letting the offer builder pick a winner.
        qos: bool,
        /// R311y372 — `--lowlatency` offers the Z_EXT_LOWLATENCY transport ext on
        /// the InitSyn, so a peer that also offers it negotiates the lean
        /// transport that drops the Frame(sn) wrapper on the data path.
        /// Feature-uniform (always parsed + banner-logged); `false` without
        /// `--lowlatency` OR when the demo was built without the
        /// `transport-lowlatency` feature, in which case the flag is inert.
        /// R311y435 moved WHERE that inertness is decided: the flag now feeds
        /// `runner::initiator_offer`, which drops an unbuildable capability from
        /// the `SessionOffer` before the library sees it, because the library
        /// seam (`SessionLinkActions::apply_offer`) deliberately ERRORS on one
        /// instead of downgrading. Initiator-only and one-shot-only, like
        /// `namespace`: the reconnect path is out of demo scope, and an
        /// acceptor's lowlatency offer is not exercised by the demo.
        lowlatency: bool,
        /// R311y433 — `--compression` offers the Z_EXT_COMPRESSION unit ext (id
        /// 0x6) on the InitSyn, so a peer that also offers it negotiates the
        /// per-batch lz4 wrap on every post-establishment batch. Feature-uniform
        /// and inert-when-unbuilt on the same `initiator_offer` seam as
        /// `lowlatency`; initiator-only and one-shot-only.
        ///
        /// COMBINABLE with `--lowlatency` since R311y435, and the history is
        /// worth keeping because the guard outlived its reason by a round.
        /// R311y433 rejected the pair as having no coherent cross-impl wire
        /// meaning; R311y434 showed that was true only of a wz defect (wz wrapped
        /// compression OUTSIDE the lean encode, while zenoh's lean transport
        /// serializes straight to the link behind a 4-byte length prefix and
        /// never touches `WBatch` / `BatchHeader` —
        /// `zenoh-transport-1.5.0` `unicast/lowlatency/link.rs:33-73`), fixed it,
        /// and kept the rejection for a narrower LOCAL reason: `session_open` had
        /// one entrypoint per MODE and none staged both offers. R311y435's
        /// `initiate_and_open_session_with_staging` takes the SET, so that reason
        /// is gone and the guard went with it. On a lean link the negotiated wrap
        /// is INERT in wz exactly as in zenoh.
        compression: bool,
        /// R311y505 — `--shm` offers the SHM establishment capability on the
        /// InitSyn: a UNIT ext at id 0x2 (`extshm::SHM_ESTABLISHMENT_EXT_ID`),
        /// ANDed against whatever the peer reflects.
        ///
        /// It exists to put that offer in front of a FOREIGN peer, which nothing
        /// could do before: the library has carried
        /// `SessionOffer::with_shm` and `connect_and_open_session_with_shm` since
        /// R3b, but no spawnable binary ever set them, so the one extension wz
        /// places in zenoh's establishment ext space had never been on a wire a
        /// real zenohd read.
        ///
        /// Same `initiator_offer` seam as `lowlatency` / `compression`:
        /// feature-uniform, inert when `session-extshm` is unbuilt,
        /// initiator-only and one-shot-only. Combinable with both.
        shm: bool,
        /// R2376 (open-debt item 15, `session-reconnect`) — the RE-SCOUTING
        /// reopen plan, present exactly when this Initiator's endpoint came
        /// from `--scout` rather than from `--connect`.
        ///
        /// `--scout` resolves ONE locator out of a Hello and from there the two
        /// paths were deliberately "indistinguishable" (main.rs), which is right
        /// for the one-shot open and WRONG for the supervised one: pico's reopen
        /// task re-enters `_z_open`, whose no-locator branch scouts AGAIN
        /// (`_z_locators_by_scout`), so a discovered peer that comes back at a
        /// different address is found again. Carrying the plan rather than only
        /// its first answer is what lets the supervisor do that.
        ///
        /// `None` for a `--connect` Initiator — that is pico's other branch,
        /// which re-dials the configured endpoint and does not scout. Also
        /// `None` without `--reconnect`: a one-shot open never reopens, so it
        /// has no plan to retain.
        rescout: Option<RescoutPlan>,
        /// Item 751 — the south partition this client's session carries: set
        /// before the handshake, so its Open announces the bound the partition
        /// gives the remote and a remote the rules refuse fails the open, as
        /// upstream's client does. `Auto` (announce nothing) unless
        /// `--gateway-south` was given, which `main` admits on a one-shot
        /// `--connect` only.
        south_partition: wz::runtime_tokio::region_partition::SouthPartition,
    },
}

/// R2376 — what a supervised `--scout` client needs to scout AGAIN after a link
/// loss: the identity it announces and the group it announces on.
///
/// A named struct rather than two threaded parameters, for the reason the
/// `StorageVolumeArgs` doc gives one field down: the zid is a `Vec<u8>` and
/// the socket carries its own optionals, so a call site that took them
/// positionally would be the shape a later edit transposes. It carries no
/// window or cadence because those are the scouting path's own constants — the
/// reopen plan scouts the way `--scout` scouts.
#[derive(Clone, Debug)]
pub(crate) struct RescoutPlan {
    /// The zid the Scout announces, so a responder logging the scouter sees the
    /// same identity the re-opened session then carries — the property
    /// `scout_for_peer_locator` already keeps for the FIRST open.
    pub(crate) zid: Vec<u8>,
    /// The group, port, interface and TTL to re-scout on: the operator's
    /// `--scout-addr` / `--scout-iface` / `--scout-ttl`, or the defaults.
    pub(crate) socket: ScoutSocketArgs,
}

/// R219 — publisher-task operation kind. `Put` carries the
/// application payload (`--value <text>`); `Delete` is payload-
/// less (zenoh-pico's `z_delete` wire form: `MsgDel` body, no
/// `payload_len`/`payload` fields). The same publisher_task drives
/// both shapes — Established-gating, optional `DECLARE` preamble,
/// and the BURST_COUNT emission loop are invariant; only the
/// inner action call (`send_push_literal`/`_aliased` vs
/// `send_push_del_literal`/`_aliased`) differs at the dispatch
/// site.
#[derive(Clone, Debug)]
pub(crate) enum PushOperation {
    Put { value: String },
    Delete,
}

/// R311y497 — the `--storage-volume <path.so>` + `--storage-volume-config <text>`
/// pair, as ONE value.
///
/// A struct rather than two `Option<String>` parameters threaded side by side into
/// [`crate::runner::run_storage_host`]: two adjacent same-typed optionals are the
/// shape a caller silently transposes, and a transposed pair here would `dlopen`
/// the operator's config text and hand the volume its own path as a directory.
/// The config is `Option` INSIDE the struct because a volume may legitimately need
/// none, while a path is what makes the whole thing exist.
///
/// Deliberately singular: a dynamic volume is configured, and pairing an i-th config to an
/// i-th path by argv order is an operator interface that misfires silently. One
/// loaded volume is the honest MVP bound; N is a mechanical follow-up that needs a
/// pairing syntax, not a second `Vec`.
/// R311y503 — `--storage-gc-period-ms <ms>` / `--storage-gc-lifespan-ms <ms>`:
/// the per-storage garbage-collection policy every storage this host spawns is
/// created with.
///
/// In zenoh this is per-storage CONFIG FILE state
/// (`garbage_collection: { period_s, lifespan_s }`, `backend-traits/config.rs`),
/// read by the host when it spawns the storage — NOT something a remote client
/// writes. The demo has no config file, so its flags are that surface, and they
/// are deliberately host-side for the same reason: the `storage-add` wire intent
/// carries a name and a keyexpr, and letting a remote peer choose how long this
/// node retains metadata would be a policy decision on the wrong side of the
/// admin gate.
///
/// Absent flags mean zenoh's defaults (30 s period, 86400 s lifespan), which is
/// what `GarbageCollectionConfig::default` already supplies — so the struct
/// carries only the OVERRIDES and an un-flagged host is byte-identical to the
/// pre-R311y503 one.
#[cfg(feature = "adminspace-config-hotreload")]
#[derive(Default, Clone, Copy)]
pub(crate) struct StorageGcArgs {
    /// Sweep interval override, in milliseconds.
    pub(crate) period_ms: Option<u64>,
    /// Metadata-age cutoff override, in milliseconds. `0` collects every entry
    /// on the next sweep, which is how a test makes a 24-hour default observable
    /// without waiting a day.
    pub(crate) lifespan_ms: Option<u64>,
}

#[cfg(feature = "adminspace-config-hotreload")]
pub(crate) struct DynamicVolumeArgs {
    /// The `.so`s to `dlopen`, in argv order. A volume's registry id is NOT taken
    /// from here — it is what the `.so` itself declares, so two different
    /// libraries cannot be registered under one operator-chosen name.
    pub(crate) paths: Vec<String>,
    /// The `--storage-volume-config` values, in argv order and UNRESOLVED: which
    /// volume each one configures is decided by [`bind_volume_configs`] once the
    /// ids are known, because a wz volume declares its own id and nothing before
    /// `dlopen` can read it.
    pub(crate) configs: Vec<String>,
}

/// Whether `key` is shaped like a volume id rather than like a path — ASCII
/// alphanumeric, `_` and `-`, non-empty.
///
/// This exists so [`bind_volume_configs`] can tell an operator who MEANT to name
/// a volume and got the id wrong from one who never meant to name one at all. It
/// is the shape the bundled example volume's declared id has (`wzvol_example`);
/// a filesystem path reaches it only as a bare relative name with no `/` and no
/// `.`, and such a config must be written `./a=b` to be read as a directory. That
/// cost is paid deliberately: the alternative is reading `influx=/data` as a
/// DIRECTORY called `influx=/data` when the operator misspelled a volume id.
#[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
fn looks_like_volume_id(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// R2436 (§5.24 `storage-mgr-dynamic-volume-loading`) — bind each
/// `--storage-volume-config` value to the volume it configures, BY THE VOLUME'S
/// DECLARED ID, and return one config per `volume_ids` entry in that order.
///
/// ## Why by name, and why this is upstream's shape rather than a wz invention
///
/// The residual this discharges said N volumes "need a pairing syntax, not a
/// second `Vec`", and that pairing an i-th config to an i-th path by argv order
/// "is an interface that misfires silently". Both halves are still true; what was
/// missing is that upstream had already answered the first. At the pin a volume
/// is not a positional entry at all — the storage manager's `volumes` field is a
/// JSON OBJECT whose KEY is the volume's name (`plugins/zenoh-backend-traits` @
/// `for (name, config) in configs`), each record carrying its own `__path__` and
/// its remaining config INSIDE it, and a storage selects one by that same name
/// through the volume-id field of its own record. So upstream never pairs by
/// ordinal, duplicate names are impossible by construction, and a volume's config
/// travels WITH the volume.
///
/// This function is the argv analogue of exactly that, and it deliberately reuses
/// the id a wz volume ALREADY publishes: the one the `.so` declares, the one the
/// load site logs, and the one a foreign client writes in
/// `storage-add <name>@<volume_id>:<keyexpr>`. One namespace, three seams — an
/// operator who can name a volume to a client can name it to this flag.
///
/// ## The accept / reject set, which is the whole content of this function
///
/// A value is KEYED iff the text before its first `=` is
/// [`looks_like_volume_id`]; everything after that `=` is the config, verbatim,
/// so a config may itself contain `=`. Any other value is BARE.
///
/// * KEYED naming a LOADED id binds to it.
/// * KEYED naming an UNLOADED id is REFUSED naming the loaded ids. A config that
///   silently applies to nothing is how a storage comes up on a default root the
///   operator never asked for.
/// * BARE is accepted only when exactly ONE volume is loaded — the shipped
///   pre-R2436 spelling, which stays byte-identical so an operator script and
///   Layer E14 keep working. With N loaded it is REFUSED naming the ids, because
///   the one thing this must never do is guess which volume was meant.
/// * Two configs for one volume is REFUSED rather than last-wins.
///
/// Returned as `Result` rather than exiting, for the reason
/// [`parse_connect_retry`] gives: a parser that exits cannot be tested, and the
/// accept/reject set above is what there is to test.
///
/// `volume_ids` is assumed duplicate-free; the load site refuses two `.so`s that
/// declare one id before calling here, since that ambiguity is the volume set's
/// to reject, not this binding's.
#[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
pub(crate) fn bind_volume_configs(
    volume_ids: &[String],
    configs: &[String],
) -> Result<Vec<Option<String>>, String> {
    let mut bound: Vec<Option<String>> = vec![None; volume_ids.len()];
    let render_ids = || {
        volume_ids
            .iter()
            .map(|id| format!("'{id}'"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for value in configs {
        let named = value
            .split_once('=')
            .filter(|(key, _)| looks_like_volume_id(key));
        let (idx, config) = match named {
            // An id-shaped key that IS loaded: the upstream binding.
            Some((key, rest)) if volume_ids.iter().any(|id| id == key) => {
                let idx = volume_ids
                    .iter()
                    .position(|id| id == key)
                    .expect("the arm guard just found it");
                (idx, rest.to_string())
            }
            // An id-shaped key that is NOT loaded. Refused rather than read as a
            // directory literally called `<key>=<rest>`, which is the misfire this
            // whole binding exists to remove.
            Some((key, _)) => {
                return Err(format!(
                    "--storage-volume-config {value:?} names volume '{key}', which no loaded \
                     --storage-volume declares (loaded: {}). A volume's id is what its .so \
                     declares, not its path; write a literal path beginning with `./` if a \
                     config really is a bare name containing `=`",
                    render_ids()
                ));
            }
            None if volume_ids.len() == 1 => (0, value.clone()),
            None => {
                return Err(format!(
                    "--storage-volume-config {value:?} does not name a volume, and {} volumes \
                     are loaded ({}). Write it as <volume_id>=<config>; the id is the one the \
                     .so declares, the same one a client writes in \
                     `storage-add <name>@<volume_id>:<keyexpr>`",
                    volume_ids.len(),
                    render_ids()
                ));
            }
        };
        if bound[idx].is_some() {
            return Err(format!(
                "--storage-volume-config given twice for volume '{}'; one volume takes one \
                 config",
                volume_ids[idx]
            ));
        }
        bound[idx] = Some(config);
    }
    Ok(bound)
}

/// Every `<flag> <value>` pair in `args`, in argv order.
///
/// `--check-topology` is repeatable because a deployment is a set of nodes, and
/// `parse_pair` silently keeps only the first. A flag that accepts one value
/// while its concept is plural is the shape that makes an operator's second
/// occurrence disappear without a word.
#[cfg(feature = "zenoh-config")]
pub(crate) fn parse_repeated(args: &[String], flag: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .collect()
}

/// R2896 (open-debt item 751, rules 8d+8e) — `--peer-mode <peer-to-peer|linkstate>`,
/// read the same way by both mesh run-modes: `Ok(true)` is wz's link-state
/// peer extension, `Ok(false)` gossip, and absence is gossip because that is
/// the pin's only peer mode (its peer hat passes `full_linkstate` false,
/// `zenoh/src/net/routing/hat/peer/mod.rs` @ `Bound::South => {`). A router
/// reads it too because a mode has to be the same across a subsystem: the
/// router's peer region must run what its peers run. `Err` names the bad
/// value. Gated on the two consumers, as `parse_max_sessions` below is.
#[cfg(any(
    feature = "routing-peer",
    feature = "router-hat-router",
    feature = "engine-coop"
))]
pub(crate) fn parse_peer_mode(args: &[String]) -> Result<bool, String> {
    match parse_pair(args, "--peer-mode").as_deref() {
        None | Some("peer-to-peer") => Ok(false),
        Some("linkstate") => Ok(true),
        Some(other) => Err(format!(
            "--peer-mode {other}: expected `peer-to-peer` or `linkstate`"
        )),
    }
}

/// Item 751 — `--gateway-south <partition>`: the node's south partition, as
/// JSON5 text in the shape upstream's `gateway/south` value takes (`"auto"`, or
/// a list of subregions with their filters). Read by the config reader's own
/// reader of that key (`gateway_south_of`), so the flag and a future config
/// expansion cannot accept different documents. Absent is the `auto` preset.
///
/// Read in every build: the one-shot client, which every build has, carries the
/// partition to its session as the mesh run-modes do to theirs.
///
/// The reader lives in the config reader, so a build without `zenoh-config`
/// has none, and the flag is then refused rather than ignored.
pub(crate) fn parse_gateway_south(
    args: &[String],
) -> Result<wz::runtime_tokio::region_partition::SouthPartition, String> {
    let Some(text) = parse_pair(args, "--gateway-south") else {
        return Ok(wz::runtime_tokio::region_partition::SouthPartition::Auto);
    };
    #[cfg(feature = "zenoh-config")]
    {
        let value = wz::runtime_tokio::json5::parse(&text)
            .map_err(|e| format!("--gateway-south {text:?} is not a JSON5 value: {e}"))?;
        wz::runtime_tokio::zenoh_config::gateway_south_of(&value)
            .map_err(|e| format!("--gateway-south {text:?}: {e}"))
    }
    #[cfg(not(feature = "zenoh-config"))]
    {
        Err(format!(
            "--gateway-south {text:?} requires the `zenoh-config` feature, whose \
             reader parses it (build: cargo build -p wz-ap-demo --features \
             zenoh-config)"
        ))
    }
}

/// `--max-links <N>`, the links to one peer the node aggregates (`transport/unicast/max_links`,
/// which a document's key expands to). A malformed or zero value warns and falls back to one link,
/// as it always has; a count past the links a face of this build holds is refused, as an open of a
/// document is refused for it, since a face's snapshot would leave out links the node holds.
#[cfg(feature = "transport-multilink")]
pub(crate) fn parse_max_links(
    args: &[String],
) -> Result<usize, wz::runtime_tokio::face_links::LinksPastFace> {
    let max_links = parse_pair(args, "--max-links")
        .map(|s| match s.trim().parse::<usize>() {
            Ok(n) if n >= 1 => n,
            Ok(_) => {
                eprintln!("wz-ap-demo: --max-links must be >= 1; using 1 (single-link)");
                1
            }
            Err(_) => {
                eprintln!("wz-ap-demo: --max-links '{s}' is not a number; using 1 (single-link)");
                1
            }
        })
        .unwrap_or(1);
    wz::runtime_tokio::face_links::admit_max_links(max_links)
}

/// R2758 — `--max-sessions <N>`, read the same way by every run-mode.
///
/// A FREE FUNCTION rather than a local in one branch, because two run-modes
/// take the flag (`--peer` and `--router-hat`) and a flag parsed twice is a
/// flag that can come to mean two things. Measured: the first version parsed
/// it inside the peer arm and the router-hat could not see the binding.
///
/// A malformed or zero value WARNS and falls back to upstream's default rather
/// than aborting — `--max-links`'s rule, and `--max-payload`'s before it. Zero
/// is refused by name: a node that admits no peer at all is never what an
/// operator meant, and silently honouring it would read as the bound working.
///
/// ⚠ GATED ON ITS TWO CONSUMERS' FEATURES, not left open. `--peer` sits behind
/// `routing-peer` and `--router-hat` behind `router-hat-router`; a build with
/// neither parses no run-mode that takes the flag, and an ungated helper is
/// then dead code that `-D warnings` refuses. Measured: the ungated form
/// compiled at the wide feature set and failed the one-feature leg.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn parse_max_sessions(args: &[String]) -> usize {
    let default = wz::runtime_tokio::config::DEFAULT_MAX_SESSIONS;
    parse_pair(args, "--max-sessions")
        .map(|s| match s.trim().parse::<usize>() {
            Ok(n) if n >= 1 => n,
            Ok(_) => {
                eprintln!("wz-ap-demo: --max-sessions must be >= 1; using {default}");
                default
            }
            Err(_) => {
                eprintln!("wz-ap-demo: --max-sessions '{s}' is not a number; using {default}");
                default
            }
        })
        .unwrap_or(default)
}

/// `--multicast-max-sessions <N>`: how many members the router's group face holds at once, the
/// flag a document's `transport/multicast/max_sessions` expands to. `None` when the flag is
/// absent, which states no cap: the face's table rows are then the bound.
///
/// A value that is not a count is an error rather than a warning and a default, unlike
/// `--max-sessions`: the face would otherwise hold a cap nobody stated. Zero is a count, as
/// upstream's `usize` takes it, and a face under it admits no member.
#[cfg(feature = "router-hat-router")]
pub(crate) fn parse_multicast_max_sessions(args: &[String]) -> Result<Option<usize>, String> {
    parse_pair(args, "--multicast-max-sessions")
        .map(|s| {
            s.trim().parse::<usize>().map_err(|_| {
                format!("--multicast-max-sessions expects a count of members, got '{s}'")
            })
        })
        .transpose()
}

/// `--accept-pending <N>` and `--accept-timeout-ms <MS>`: how many inbound links may be
/// mid-handshake at once and how long each gets, the two keys upstream keeps under
/// `transport/unicast` (`accept_pending`, `accept_timeout`). Absent, upstream's own, a hundred and
/// ten seconds ([`wz::runtime_tokio::accept_bounds::AcceptBounds`]).
///
/// A zero or malformed value WARNS and keeps the default, as `--max-sessions` does: a router that
/// accepts none is never what an operator meant. A test that connects many sessions at once names a
/// larger count, since a burst past the default is closed at once, as upstream's router closes it.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn parse_accept_bounds(
    args: &[String],
) -> wz::runtime_tokio::accept_bounds::AcceptBounds {
    let mut bounds = wz::runtime_tokio::accept_bounds::AcceptBounds::default();
    if let Some(s) = parse_pair(args, "--accept-pending") {
        match s.trim().parse::<usize>() {
            Ok(n) if n >= 1 => bounds.pending = n,
            _ => eprintln!(
                "wz-ap-demo: --accept-pending '{s}' is not a number >= 1; using {}",
                bounds.pending
            ),
        }
    }
    if let Some(s) = parse_pair(args, "--accept-timeout-ms") {
        match s.trim().parse::<u64>() {
            Ok(n) if n >= 1 => bounds.timeout_ms = n,
            _ => eprintln!(
                "wz-ap-demo: --accept-timeout-ms '{s}' is not a number >= 1; using {}",
                bounds.timeout_ms
            ),
        }
    }
    bounds
}

pub(crate) fn parse_pair(args: &[String], flag: &str) -> Option<String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == flag {
            return it.next().cloned();
        }
    }
    None
}

/// The certificate a `tls/...` dial presents when the listener asks for one (mutual TLS): the
/// `--tls-connect-cert` and `--tls-connect-key` PEM paths, both or neither. zenoh
/// `transport/link/tls/connect_certificate` and `connect_private_key`. The zid its key names is
/// the zid the dialling node proves to the listener (decision D1 of
/// `docs/session-lifecycle-intent.md`), so a node that claims it with `--zid` is a commander a
/// listener can grant verbs to.
///
/// The key is read only by the dial that presents it, which a build without `tls` does not have;
/// the certificate is also named in the client's banner, so it is read in every build.
#[derive(Debug, Clone, Default)]
pub(crate) struct TlsConnectIdentity {
    pub cert: Option<String>,
    #[cfg(feature = "tls")]
    pub key: Option<String>,
}

impl TlsConnectIdentity {
    /// The two flags as the arguments give them.
    pub(crate) fn from_args(args: &[String]) -> Self {
        Self {
            cert: parse_pair(args, "--tls-connect-cert"),
            #[cfg(feature = "tls")]
            key: parse_pair(args, "--tls-connect-key"),
        }
    }
}

/// The root a `tls/...` listen verifies its clients' certificates against when `--tls-mtls` asks
/// for mutual TLS: `--tls-ca`, which upstream reads for both directions
/// (`transport/link/tls/enable_mtls` with `root_ca_certificate`). `None` without `--tls-mtls`,
/// and then the listener asks no client for a certificate. Read by the two run-modes that listen
/// with a client's certificate in view, the peer mesh and the router-hat.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
pub(crate) fn parse_tls_client_ca(args: &[String]) -> Option<String> {
    if args.iter().any(|a| a == "--tls-mtls") {
        parse_pair(args, "--tls-ca")
    } else {
        None
    }
}

/// `--cpu-share <percent>` and `--max-data-wait <ms>`: what the operator declares about the CPU this
/// router-hat may count on (`docs/router-data-plane-scaling.md` section 7.4).
///
/// `Ok(None)` when neither is given: nothing is declared, nothing is promised, and `--max-sessions`
/// is the only bound. A declaration that cannot be a promise is an ERROR, unlike `--max-sessions`'s
/// warn-and-default: the default there is a bound, and the default here would be no promise at all,
/// which an operator who asked for one would read as the promise holding.
///
/// `--cpu-share` is a percent of ONE core, decimals allowed (`1.3` is 13000 parts per million).
/// `--max-data-wait` is the longest a frame may wait for the session loop, in milliseconds, and
/// bounds the sessions further; it is only meaningful beside a share.
#[cfg(feature = "router-hat-router")]
pub(crate) fn parse_capacity_contract(
    args: &[String],
) -> Result<Option<wz::runtime_tokio::capacity::CapacityContract>, String> {
    use wz::runtime_tokio::capacity::CapacityContract;
    let share = parse_pair(args, "--cpu-share");
    let wait = parse_pair(args, "--max-data-wait");
    let Some(share) = share else {
        return match wait {
            None => Ok(None),
            Some(_) => {
                Err("--max-data-wait bounds a declared share: give --cpu-share as well".to_string())
            }
        };
    };
    let percent: f64 = share
        .trim()
        .parse()
        .map_err(|_| format!("--cpu-share '{share}' is not a number of percent"))?;
    if !percent.is_finite() || percent <= 0.0 {
        return Err(format!("--cpu-share '{share}' must be above zero"));
    }
    let ppm = (percent * 10_000.0).round();
    if ppm < 1.0 || ppm > f64::from(u32::MAX) {
        return Err(format!(
            "--cpu-share '{share}' is out of range: from 0.0001 to 429496 percent of a core"
        ));
    }
    let contract = CapacityContract::new(ppm as u32).map_err(|e| format!("--cpu-share: {e:?}"))?;
    match wait {
        None => Ok(Some(contract)),
        Some(wait) => {
            let ms: u32 = wait
                .trim()
                .parse()
                .map_err(|_| format!("--max-data-wait '{wait}' is not a number of milliseconds"))?;
            contract
                .with_data_wait_ms(ms)
                .map(Some)
                .map_err(|e| format!("--max-data-wait: {e:?}"))
        }
    }
}

/// §5.23 `adminspace-core` — `--metadata <value>`: the node config's
/// `metadata`, a JSON5 value, which a `--config` file's `metadata` key expands
/// to. Every run-mode that hosts an adminspace serves it as `local_data`'s
/// `metadata`.
///
/// Read ONCE, before any run-mode starts, and refused rather than dropped when
/// it cannot be served: a value that is not JSON5, or that holds a number
/// literal upstream's parser cannot read, is one a zenoh node would not start
/// on, and a node that started with its metadata silently missing is the
/// misconfiguration `--config` exists to end. A file's value never fails here —
/// the config reader refused it first — so this refusal is for a flag typed by
/// hand.
pub(crate) fn metadata_flag(
    args: &[String],
) -> Result<Option<wz::runtime_tokio::json5::Json5Value>, String> {
    let Some(text) = parse_pair(args, "--metadata") else {
        return Ok(None);
    };
    let value = wz::runtime_tokio::json5::parse(&text)
        .map_err(|e| format!("--metadata {text:?} is not a JSON5 value: {e}"))?;
    value
        .to_upstream_value_json_text()
        .map_err(|e| format!("--metadata: {e}; stock zenoh refuses it too"))?;
    Ok(Some(value))
}

/// `--aggregation-subscribers <list>` and `--aggregation-publishers <list>`: the
/// node config's `aggregation/subscribers` and `aggregation/publishers`, each a
/// JSON5 list of key expressions, which a `--config` file's keys expand to. The
/// node's session, or a peer node's own declarations, declare under them. An
/// absent flag is an empty list; a member that is not a key expression, and a
/// list in a build without the inclusion test that applies it, are refused.
pub(crate) fn declaration_aggregation_flags(
    args: &[String],
) -> Result<wz::runtime_tokio::declaration_aggregation::DeclarationAggregation, String> {
    fn list(args: &[String], flag: &str) -> Result<Vec<String>, String> {
        let Some(text) = parse_pair(args, flag) else {
            return Ok(Vec::new());
        };
        match wz::runtime_tokio::json5::parse(&text) {
            Ok(wz::runtime_tokio::json5::Json5Value::Array(items)) => items
                .into_iter()
                .map(|item| match item {
                    wz::runtime_tokio::json5::Json5Value::String(key) => Ok(key),
                    _ => Err(format!("{flag} {text:?} must be a list of key expressions")),
                })
                .collect(),
            _ => Err(format!("{flag} {text:?} must be a list of key expressions")),
        }
    }
    let subscribers = list(args, "--aggregation-subscribers")?;
    let publishers = list(args, "--aggregation-publishers")?;
    wz::runtime_tokio::declaration_aggregation::DeclarationAggregation::new(subscribers, publishers)
        .map_err(|e| format!("--aggregation-subscribers / --aggregation-publishers: {e}"))
}

/// §5.23 `adminspace-core` — the admin space a single-session run hosts on its
/// own session (`--config-queryable`): the read and write permits it starts
/// with and the `metadata` its `local_data` serves. The role in its keys is not
/// here: it is the session's, read off the handshake params by the library.
///
/// Read only where the build compiles the host (`adminspace-core`); a build
/// without it parses the flag so it can refuse it by name, and never reaches a
/// reader of the fields.
#[cfg_attr(not(feature = "adminspace-core"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionAdminSpec {
    /// `permissions.read`; `--no-admin-read` clears it.
    pub(crate) read: bool,
    /// `permissions.write`; `--config-write-permit` sets it.
    pub(crate) write: bool,
    /// `--metadata`, already refused by [`metadata_flag`] if upstream cannot
    /// read it.
    pub(crate) metadata: Option<wz::runtime_tokio::json5::Json5Value>,
}

/// What keeps the single-session run-mode `flag` from hosting an admin space,
/// or `None` when it hosts one (and for every other run-mode, whose hosts are
/// their own arms').
///
/// The one-shot acceptor hosts none: its listener is bound and held inside the
/// open helper, so its `local_data` could not list the locator it accepts on,
/// and a document listing no locator for a node that listens would be wrong
/// rather than incomplete. A client binds nothing, so its empty list is
/// upstream's answer too.
///
/// One answer for the expansion, which withholds the admin keys from such a
/// run, and for `main`, which refuses the typed flag: a stock config the
/// expansion hands over must never be one this binary exits(2) on.
///
/// On the cooperative engine (`coop`) every single-session run hosts it: the
/// zenoh crate's session declares the admin space its configuration enables, a
/// listening peer's as a client's, with the locators the session holds.
pub(crate) fn single_session_admin_refusal(flag: &str, coop: bool) -> Option<&'static str> {
    if coop {
        return None;
    }
    match flag {
        "--listen" => Some("an adminspace host (the one-shot acceptor serves none; --peer does)"),
        "--connect" | "--scout" if !cfg!(feature = "adminspace-core") => Some(
            "an adminspace host (this build's single-session run-modes serve none; \
             the adminspace-core feature compiles one)",
        ),
        _ => None,
    }
}

/// How the run-mode a `--config` run selects hosts the admin space its
/// configuration enables, which the daemon reading does in every mode.
#[cfg(feature = "zenoh-config")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DaemonAdminHost {
    /// The run-mode hosts it with no flag: the router host in a build with its
    /// admin host, and the storage host.
    Always,
    /// The run-mode hosts it when `--config-queryable` is on its argv.
    OnTheFlag,
    /// The run-mode hosts none; the `&str` names what is missing.
    Nowhere(&'static str),
}

/// The admin host of the run-mode `run_flag`, typed or selected by the file, on
/// the cooperative engine where `coop`; `None` is a document that selects no
/// run-mode.
///
/// The single-session runs answer through `single_session_admin_refusal`, the
/// same answer `main` refuses a typed `--config-queryable` by, so the flag this
/// hands over is never one the binary exits(2) on.
#[cfg(feature = "zenoh-config")]
fn daemon_admin_host(run_flag: Option<&str>, coop: bool) -> DaemonAdminHost {
    match run_flag {
        Some("--router-hat") => {
            if cfg!(feature = "adminspace-router-linkstate") {
                DaemonAdminHost::Always
            } else {
                DaemonAdminHost::Nowhere(
                    "an adminspace host (this build's router serves none; \
                     the adminspace-router-linkstate feature compiles one)",
                )
            }
        }
        Some("--storage-host") => DaemonAdminHost::Always,
        Some("--peer") | Some("--client-node") => DaemonAdminHost::OnTheFlag,
        Some(flag) => single_session_admin_refusal(flag, coop)
            .map_or(DaemonAdminHost::OnTheFlag, DaemonAdminHost::Nowhere),
        None => DaemonAdminHost::Nowhere("an adminspace host (this document selects no run-mode)"),
    }
}

/// [`daemon_admin_host`] for a configuration that `enables` an admin space, and
/// `Nowhere` for one that enables none: whether there is an admin space to host
/// is the configuration's answer, not the run-mode's.
#[cfg(feature = "zenoh-config")]
fn admin_host_of(enables: bool, run_flag: Option<&str>, coop: bool) -> DaemonAdminHost {
    if enables {
        daemon_admin_host(run_flag, coop)
    } else {
        DaemonAdminHost::Nowhere("an adminspace (this configuration enables none)")
    }
}

/// §5.23 `adminspace-core` — the admin space the single-session run `flag`
/// hosts, on the cooperative engine where `coop`, read off `args`: `None`
/// without `--config-queryable`.
///
/// Without it the permit flags and `--metadata` are inert, as they are on a
/// `--peer` that hosts none: a stock config whose block names a permit and not
/// `enabled` expands to the permit alone, and refusing that would stop a node
/// on a document upstream starts. `--config-writable` is accepted beside it and
/// adds nothing: the single-session host declares the config-write subscriber
/// with the queryable, as upstream's admin space always does, and the permit is
/// what decides whether a write is applied.
pub(crate) fn session_admin_spec(
    args: &[String],
    flag: &str,
    metadata: Option<wz::runtime_tokio::json5::Json5Value>,
    coop: bool,
) -> Result<Option<SessionAdminSpec>, String> {
    let typed = |name: &str| args.iter().any(|a| a == name);
    if !typed("--config-queryable") {
        return Ok(None);
    }
    if let Some(missing) = single_session_admin_refusal(flag, coop) {
        return Err(format!("--config-queryable on {flag} needs {missing}"));
    }
    Ok(Some(SessionAdminSpec {
        read: !typed("--no-admin-read"),
        write: typed("--config-write-permit"),
        metadata,
    }))
}

/// R2099 (open-debt item 512) — one spelling of "an endpoint LIST on argv":
/// comma-separated, each member trimmed, empty members dropped.
///
/// The shape `--connect` has always had, promoted to a named function because
/// this round gives it to `--peer` and `--router-hat` too. `listen/endpoints` and
/// `connect/endpoints` are both LISTS in a stock zenoh document, and until this
/// round wz's two BINDING run-modes took a single address — so a document naming
/// two listen endpoints came up bound to one of them, with the key still reported
/// APPLIED. A shared function rather than a third inline `split(',')` because
/// three copies of a splitter is three opinions about what an empty member means.
///
/// Empty members are DROPPED rather than kept as `""`: a trailing comma is a
/// typo, and an empty string reaches `plan_endpoint` as a malformed locator whose
/// error names the empty string — an error about the user's typo, told in a way
/// that does not name it. Dropping leaves `--peer ""` (a genuinely empty value)
/// to be caught by `bind_all_endpoints`'s empty-list refusal, which says exactly
/// that.
pub(crate) fn split_endpoint_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

/// R311y842 — turn the stock zenoh config an operator already has into the
/// argv this binary would otherwise have to be given by hand.
///
/// ## Why an argv EXPANSION rather than a second configuration path
///
/// Every flag below already has a meaning, a parser and tests. A `--config`
/// that reached past them into the runtime would be a second way to say the
/// same things, and the two would drift the first time a flag's semantics
/// moved. Expanding the file into the argv the operator would have typed keeps
/// exactly one configuration path and makes the translation a pure function
/// over strings — which is why this is testable without a session, a socket or
/// a file.
///
/// ## The mapping, and why each case
///
/// | the config says | argv gains |
/// |---|---|
/// | `mode: "router"` + a listen endpoint | `--router-hat <ep>` (+ `--connect <a,b>`) |
/// | `mode: "peer"` + listen AND connect | `--peer <listen>` `--connect <a,b>` |
/// | a listen endpoint otherwise | `--listen <ep>` |
/// | a connect endpoint, nothing listening | `--connect <ep>` |
/// | `transport/unicast/max_links` | `--max-links <n>` |
/// | `transport/unicast/qos/enabled: true` | `--qos` |
/// | `transport/unicast/lowlatency: true` | `--lowlatency` |
/// | `transport/unicast/compression/enabled: true` | `--compression` |
/// | `transport/link/tx/batch_size` | `--batch-size <n>` |
/// | `transport/link/tx/lease` | `--lease-ms <n>` |
/// | `transport/link/{tcp,tls}/so_{rcvbuf,sndbuf}` | `--link-config <kind>#<key>=<n>` (R2593) |
/// | `transport/link/unixpipe/file_access_mask` | `--link-config unixpipe#file_mask=<n>` |
/// | `transport/link/tls/close_link_on_expiration: true` | `--link-config <kind>#close_link_on_expiration=true` for tls, quic and quic-datagram |
/// | anything, on a run-mode that hosts its adminspace on the flag | `--config-queryable` |
/// | anything, on the `--coop-engine` storage host of a build that loads plugins of a library | `--cfg plugins_loading/enabled:true` |
/// | `plugins_loading/search_dirs`, on that host | `--cfg plugins_loading/search_dirs:<list>` |
/// | `adminspace/permissions/read: false` | `--no-admin-read` |
/// | `adminspace/permissions/write: true` | `--config-writable` `--config-write-permit` |
///
/// ## The file is read as zenohd reads its `--config`
///
/// A `--config` run is wz's daemon entry point, so the file is read under
/// `ConfigReading::Daemon`: the file, then every write zenohd makes to it
/// before it opens a runtime (`DAEMON_OVERRIDES` in the runtime's
/// `zenoh_config`, the one place they are listed). A file that names no `mode`
/// is a router, the admin space is hosted whatever `adminspace/enabled` says,
/// and the node of the `--coop-engine` storage host looks plugins up by name
/// whatever `plugins_loading/enabled` says. A key the file states and the daemon
/// writes over is reported overridden. The library entry points keep the
/// library reading.
///
/// R311y843 added the lower nine rows. R311y842 shipped the reader with only
/// the upper five wired, so eight of the fourteen keys it reports as
/// "honoured" reached nothing — a report that is true about the reader and
/// false about the node, which is a worse position than not reading them at
/// all. `every_key_the_reader_calls_honoured_reaches_the_demo_or_is_named_as_dropped`
/// is the gate that keeps the two halves together.
///
/// zenoh states the admin space as ONE `permissions.write`; wz splits it into
/// hosting the write subscriber (`--config-writable`) and permitting the write
/// (`--config-write-permit`), so the single upstream key expands to both —
/// either alone yields a node that does not do what the operator's file says.
///
/// A role the command line ALREADY named is left alone: the file supplies
/// defaults, the command line overrides them, which is the precedence zenohd
/// itself uses for its own `--listen` against a `-c` file.
///
/// Only keys the document NAMED are applied — never a value that merely
/// resolved to a default. `qos` reads `true` out of a config that never
/// mentions it, so acting on the merged value would add `--qos` to every
/// invocation and change the transport an operator asked for.
#[cfg(feature = "zenoh-config")]
pub(crate) fn expand_stock_zenoh_config(
    rest: &[String],
    read_file: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Option<StockConfigExpansion>, String> {
    expand_stock_zenoh_config_for_build(
        rest,
        read_file,
        wz::runtime_tokio::compiled_in_link_schemes(),
    )
}

/// [`expand_stock_zenoh_config`] with the reader's link census named rather
/// than taken from this binary.
///
/// R2070 (open-debt item 487) — one function was answering two questions that
/// only look alike. "Does this key reach a flag" is about the READER's
/// key→flag mapping and is true or false whatever links are compiled in;
/// "can this node open that endpoint" is about the BUILD and is the refusal
/// this seam gained in R2070. They collided the moment the second arrived: the
/// honoured-key coverage fixture states the TLS root-CA case over a `tls/...`
/// endpoint, because `--tls-ca` has an endpoint-scheme precondition, and on a
/// default build that file is now refused before any key is read. Naming the
/// census makes each test say which of the two it is judging.
#[cfg(feature = "zenoh-config")]
pub(crate) fn expand_stock_zenoh_config_for_build(
    rest: &[String],
    read_file: impl FnOnce(&str) -> Result<String, String>,
    compiled_in_schemes: &[&str],
) -> Result<Option<StockConfigExpansion>, String> {
    use wz::runtime_tokio::zenoh_config::{ConfigReading, ZenohNodeConfig};

    let Some(path) = parse_pair(rest, "--config") else {
        return Ok(None);
    };
    let source = read_file(&path)?;
    let ingest = ZenohNodeConfig::from_json5_read_as(&source, ConfigReading::Daemon)
        .map_err(|e| format!("--config: {path}: {e}"))?;
    // A defect is refused HERE rather than surfacing as a failed bind some
    // milliseconds later, which is the whole reason `validate` exists.
    //
    // R2070 (open-debt item 487) — and the reader passes its OWN link census,
    // because a config that is perfectly correct for the stock zenohd it was
    // written for can still name a scheme THIS demo binary was not built with.
    // `validate()` alone judged the file for zenohd and let `vsock/...` or
    // `ws/...` through on a default build, which put the failure back in the
    // post-start log this refusal exists to precede.
    let defects = ingest.config.validate_for_build(Some(compiled_in_schemes));
    if !defects.is_empty() {
        let mut msg = format!("--config: {path} cannot work:");
        for d in &defects {
            msg.push_str("\n  ");
            msg.push_str(&d.to_string());
        }
        return Err(msg);
    }

    let named = |key: &str| ingest.named.contains(&key);
    // A key the file states and the daemon reading wrote over: the node does
    // what zenohd does, not what the file says.
    let daemon_overrode = |key: &str| ingest.daemon_overrode.contains(&key);
    // R2109 (open-debt item 514) — read BEFORE the ingest is taken apart below,
    // and read from the ingest rather than recomputed from `named`: what a
    // silence about `mode` MEANS is the reader's fact, not the expansion's.
    let mode_unstated = ingest.mode_left_unstated();
    // R2091 (open-debt item 508) — the BUILD axis, consulted by every site
    // rather than restated at four of them. `config_keys_the_demo_drops` was
    // the report's whole derivation before this round; it is now one of the
    // inputs to a per-key verdict, and binding the sites to it is what keeps
    // the two from drifting apart the next time a key gains a feature gate.
    let dropped_by_this_build = config_keys_the_demo_drops();
    let no_sink = |key: &str| {
        dropped_by_this_build
            .contains(&key)
            .then_some(KeyEffect::NoSinkInThisBuild)
    };
    let cfg = &ingest.config;
    let mut exp = Expansion {
        rest,
        added: Vec::new(),
        effects: Vec::new(),
    };

    // The role flags, as a set: naming ANY of them on the command line means
    // the operator has chosen the topology and the file must not second-guess
    // it. `--scout` is here because it is a role too (discover, do not dial).
    //
    // R2091 (open-debt item 508) — the set is [`RUN_MODE_ROLES`] rather than a
    // list of its own, and `--router-hat` is in it BECAUSE this round makes the
    // role expansion emit that flag: a second list would have to gain the entry
    // by hand, and a typed `--router-hat` beside a `mode: "router"` file would
    // otherwise carry the same run-mode flag twice with two addresses. The
    // table is ordered as `main` dispatches, so `find` returns the mode the
    // command line actually selects and not merely one it mentions.
    let typed_role: Option<(&str, WhatAmI)> = RUN_MODE_ROLES
        .iter()
        .copied()
        .find(|(flag, _)| exp.typed(flag));
    let role_on_cli = typed_role.is_some();

    // Which run-mode the FILE selects, and the wire role that run-mode
    // announces. `None` means this expansion selected none — either the
    // operator already chose one, or the document names no endpoint at all.
    //
    // ## R2091 (open-debt item 508) — the topology decision
    //
    // `mode: "router"` selects `--router-hat`, not `--router`.
    //
    // zenoh's `mode: "router"` is a node that announces `WhatAmI::Router` on
    // the wire and hosts the discovery a stock client's
    // `scouting/multicast/autoconnect: ["router"]` default asks for. `--router`
    // is neither of those things: `demo_session_init_params` maps
    // `NodeKind::Router` to `WhatAmI::Peer` (a stand-in kept so the R121c/e
    // accept tests are unchanged) and `run_router` spawns no responder. So the
    // file that deploys a zenoh router produced a wz node in a DIFFERENT role
    // that nothing on the network could find.  `--router-hat` is wz's router:
    // `WhatAmI::Router` on the wire, and since R2089 the responder host.
    // R2886 — and since then `--router` is the same mode under another spelling
    // ([`canonical_run_flags`]); the star concentrator described above is gone.
    //
    // Deliberately NOT `cfg!`-guarded, and that is the decision rather than an
    // omission. A guard would make the SAME file come up in a different
    // run-mode depending on which features the binary carries, which is worse
    // than a refusal: the operator gets a node that starts and is the wrong
    // thing. A build without the run-mode says so and exits(2), which is the
    // answer every other run-mode flag already gives. R311y844's rule — a key
    // whose SINK is compiled out must not turn a valid stock config into a node
    // that refuses to start — governs OPTIONAL keys, whose honest fallback is
    // to drop them; `mode` has no such fallback, because dropping it IS the
    // different-node-per-build disease. And the refusal class is not new:
    // measured on a build carrying `router-hat-router` and not `routing-router`,
    // this same file already exited 2 with "--router requires the
    // `routing-router` feature". After this round that build runs it.
    // ## R2091b (open-debt item 511) — the ROLE selects the run-mode, and the
    // endpoints only supply its address
    //
    // Until this round the run-mode was chosen by the SHAPE of the endpoint
    // lists, with `mode` used only to break the tie, so three ordinary stock
    // documents came up as something they did not say. All three measured, and
    // measured on BOTH implementations, because the claim is a divergence and a
    // divergence needs two readings:
    //
    // - `{ mode: "peer", listen: [..] }`. zenohd binds it and is findable; wz
    //   selected `--listen`, the one-shot acceptor, which answers no Scouts and
    //   leaves after a round-trip. It is not a peer deployment at all.
    // - `{ mode: "router", connect: [..] }` with no listen. zenohd binds port
    //   7447 on every interface (its own mode-dependent default) and is a
    //   ROUTER; wz selected `--connect` and came up as a CLIENT.
    // - `{ mode: "client", listen: [..], connect: [..] }`. Upstream's client
    //   binds its listen endpoints and then dials its router
    //   (`zenoh/src/net/runtime/orchestrator.rs` @
    //   `async fn start_client(&self) -> ZResult<()> {`); wz selected
    //   `--connect` and lost the listener, or `--listen` and lost the dial. It
    //   selects `--client-node` now, which keeps both.
    //
    // So: `mode` picks the run-mode, [`default_listen_endpoint`] supplies the
    // address when the document names none, and a client's `listen` is bound by
    // the client node as upstream binds it. A document that NAMES the key -- an explicitly
    // empty list included -- suppresses the default, which is also upstream's
    // behaviour (measured: an empty list starts a node that binds nothing).
    //
    // ## The cost, stated rather than hidden
    //
    // `mode: "peer"` now needs `routing-peer` and `mode: "router"` needs
    // `router-hat-router`, where before both could come up on a build with
    // neither. That is R2091's decision applied uniformly: a node that starts
    // and is the wrong thing is worse than one that refuses and says which
    // feature it wants. It is also narrower than it looks -- `--config` is
    // itself behind `zenoh-config`, which no default build carries, so the
    // population that can read a file at all is already a chosen build.
    let selected: Option<Selected> = if role_on_cli {
        None
    } else {
        let connect = &cfg.connect;
        // The address this node binds: what the document named, or upstream's
        // own default for this mode when it named nothing.
        //
        // ## R2099 (open-debt item 512) — the WHOLE list, not its first member
        //
        // This used to be `cfg.listen.first()`, and that single `.first()` was
        // item 512: a document naming two listen endpoints produced a node bound
        // to ONE of them while `listen/endpoints` was still reported APPLIED. The
        // measurement in the register is `{ mode: "router", listen: { endpoints:
        // ["tcp/127.0.0.1:0", "tcp/127.0.0.2:0"] } }` -> `--router-hat
        // tcp/127.0.0.1:0` and one `listening on` line.
        //
        // Upstream binds all of them: `bind_listeners_impl`
        // (`zenoh/src/net/runtime/orchestrator.rs:520-541`) loops the configured
        // slice calling `add_listener` on each. So the fix is (a) from the
        // register's two shapes -- IMPLEMENT the multi-bind -- and not (b), the
        // truncated report. `--peer` / `--router-hat` now take the comma list
        // `--connect` always took, and `runner::bind_all_endpoints` binds every
        // member and logs one `BOUND LISTEN ENDPOINT` line per address.
        let bind: Vec<String> = if cfg.listen.is_empty() {
            (!named("listen/endpoints"))
                .then(|| wz::runtime_tokio::zenoh_config::default_listen_endpoint(cfg.mode))
                .flatten()
                .map(|ep| vec![String::from(ep)])
                .unwrap_or_default()
        } else {
            cfg.listen.to_vec()
        };
        // The two BINDING modes take the same shape -- bind the whole listen
        // list, dial the whole connect list -- so they are one arm with the flag
        // as its only difference. A router federates by DIALLING its peer routers,
        // and `run_router_hat` reads that set off `--connect` exactly as the peer
        // arm does; the flag is withheld when the file carries no list, so a
        // lone node gains no empty argument.
        match (cfg.mode, bind) {
            // The STORAGE HOST: a peer-mode document whose `plugins` section
            // declares a storage. Only this run-mode hosts a storage manager, so
            // a file that declares one and came up as `--peer` would start a node
            // that answers no query the storage was for -- the silence this arm
            // exists to end. The host binds ONE endpoint, so a document naming
            // several is REFUSED here rather than cut to its first (item 512 is
            // that cut), and it dials nothing, so a `connect/endpoints` list is
            // reported withheld below. A router document with storages is not
            // taken: the host announces itself as a peer, and that mismatch is
            // reported on `plugins` instead of being papered over.
            (WhatAmI::Peer, eps) if !eps.is_empty() && declares_a_storage(cfg.plugins.as_ref()) => {
                if eps.len() != 1 {
                    return Err(format!(
                        "--config: {path} declares storages in plugins/storage_manager, \
                         which only the storage host runs, and the storage host binds one \
                         listen endpoint; listen/endpoints names {}",
                        eps.len()
                    ));
                }
                exp.added.push(String::from("--storage-host"));
                exp.added.push(eps[0].clone());
                Some(Selected {
                    flag: "--storage-host",
                    role: WhatAmI::Peer,
                    listen_carried: 1,
                    connect_carried: 0,
                })
            }
            (mode @ (WhatAmI::Router | WhatAmI::Peer), eps) if !eps.is_empty() => {
                let flag = if mode == WhatAmI::Router {
                    "--router-hat"
                } else {
                    "--peer"
                };
                let listen_carried = eps.len();
                exp.added.push(String::from(flag));
                exp.added.push(eps.join(","));
                if !connect.is_empty() {
                    exp.added.push("--connect".into());
                    exp.added.push(connect.join(","));
                }
                Some(Selected {
                    flag,
                    role: mode,
                    listen_carried,
                    connect_carried: connect.len(),
                })
            }
            // A binding mode whose document names an EMPTY listen list. zenohd
            // runs such a node -- it scouts and dials without accepting -- and
            // wz has no run-mode that binds nothing, so nothing is selected and
            // the verdict below says so rather than inventing an address the
            // file refused.
            (WhatAmI::Router | WhatAmI::Peer, _) => None,
            // A client that names listen endpoints binds them before it dials its
            // router (`zenoh/src/net/runtime/orchestrator.rs` @
            // `async fn start_client(&self) -> ZResult<()> {`, whose first act is
            // `bind_listeners`): the client node, which binds the whole list and
            // dials the whole connect list as the peer arm above does.
            (WhatAmI::Client, eps) if !eps.is_empty() && !connect.is_empty() => {
                let listen_carried = eps.len();
                exp.added.push("--client-node".into());
                exp.added.push(eps.join(","));
                exp.added.push("--connect".into());
                exp.added.push(connect.join(","));
                Some(Selected {
                    flag: "--client-node",
                    role: WhatAmI::Client,
                    listen_carried,
                    connect_carried: connect.len(),
                })
            }
            // R2099 — the WHOLE connect list, which is item 512's same-seam
            // residue: this arm used to emit `connect[0]` and drop the rest,
            // while `connect/endpoints` was reported Expanded. Upstream's client
            // does NOT stop at the first either -- `connect_peers_single_link`
            // (`orchestrator.rs:346-369`) walks the configured slice and returns
            // on the first endpoint that opens, which is exactly what
            // `runner::establish_link` now does with this list.
            (WhatAmI::Client, _) if !connect.is_empty() => {
                exp.added.push("--connect".into());
                exp.added.push(connect.join(","));
                Some(Selected {
                    flag: "--connect",
                    role: WhatAmI::Client,
                    // This arm is reached with no listen endpoint (the client node
                    // above takes the ones that name some), so it carries none.
                    listen_carried: 0,
                    connect_carried: connect.len(),
                })
            }
            (WhatAmI::Client, _) => None,
        }
    };

    // R2091 (open-debt item 508) — `mode` is APPLIED exactly when the run-mode
    // the endpoints selected announces the role the file asked for. Stated as a
    // comparison rather than as "some role flag was emitted", because the two
    // differ in the cases that matter: a `mode: "router"` document carrying only
    // `connect` endpoints selects `--connect`, and that comes up as a CLIENT.
    //
    // The typed half is the SAME comparison and not a blanket "the operator
    // wins": a `mode: "peer"` file beside a typed `--listen` describes the node
    // that actually came up, so calling it overridden would be a false alarm of
    // exactly the kind this verdict exists to remove.
    if named("mode") {
        exp.record(
            "mode",
            match (typed_role, selected) {
                (Some((_, role)), _) if role == cfg.mode => KeyEffect::AlreadyOnTheCommandLine,
                (Some(_), _) => KeyEffect::OverriddenOnTheCommandLine,
                (None, Some(s)) if s.role == cfg.mode => KeyEffect::Expanded,
                (None, Some(_)) => KeyEffect::NotTheRoleTheseEndpointsSelect,
                // R2091b (open-debt item 511) — reachable in exactly two ways
                // now, and they are different sentences. A CLIENT with nothing
                // to dial has no run-mode here because `--scout` is a role this
                // expansion never emits; a binding mode reaches it only by
                // naming an EMPTY listen list, which upstream honours as "bind
                // nothing" and wz has no run-mode for.
                (None, None) if cfg.mode == WhatAmI::Client => {
                    KeyEffect::WithheldFromThisRun("the document names nothing to dial")
                }
                (None, None) => KeyEffect::WithheldFromThisRun(
                    "the document names an empty listen list, and no run-mode here binds nothing",
                ),
            },
        );
    }
    if named("listen/endpoints") {
        exp.record(
            "listen/endpoints",
            match (role_on_cli, cfg.mode, cfg.listen.is_empty()) {
                (true, _, _) => KeyEffect::OverriddenOnTheCommandLine,
                // A client that listens binds its endpoints, and the client node
                // carries them (the general arm below counts them). One that names
                // nothing to dial runs no node here: upstream's would scout for a
                // router, and this expansion emits no scouting run.
                //
                // R2091b read the opposite off a live zenohd. Measured again on a
                // zenohd 1.10.2 (2026-11-14, a build machine): a client given
                // `listen: ["tcp/127.0.0.1:17449"]` and a router to connect to holds
                // a socket listening on 17449 and logs `Zenoh can be reached at:
                // tcp/127.0.0.1:17449`; the same client with no listen list holds
                // none. The source binds the listeners before it dials.
                (false, WhatAmI::Client, false) if selected.is_none() => {
                    KeyEffect::WithheldFromThisRun(
                        "a client with nothing to dial runs no node here",
                    )
                }
                // An empty list is what binding nothing already means.
                (false, _, true) => KeyEffect::AlreadyTheBehaviour,
                // R2099 (open-debt item 512) — DERIVED, not asserted: how many of
                // the document's listen endpoints the selection actually put on
                // the command line, compared against how many it named. Before
                // this round the arm read `KeyEffect::Expanded` unconditionally
                // while the selection carried `listen.first()`.
                //
                // `selected` is `Some` here by construction (a binding mode with
                // a non-empty listen list always selects its flag, and the client
                // and empty-list cases are the arms above), so a `None` would be
                // a selection that changed shape without this verdict following —
                // reported as carrying nothing, which is the safe direction.
                (false, _, false) => {
                    list_key_effect(cfg.listen.len(), selected.map_or(0, |s| s.listen_carried))
                }
            },
        );
    }
    if named("connect/endpoints") {
        let dialled = matches!(
            selected,
            Some(Selected {
                flag: "--peer" | "--client-node" | "--connect" | "--router-hat",
                ..
            })
        ) && !cfg.connect.is_empty();
        exp.record(
            "connect/endpoints",
            match (role_on_cli, cfg.connect.is_empty(), dialled) {
                (true, _, _) => KeyEffect::OverriddenOnTheCommandLine,
                (false, true, _) => KeyEffect::AlreadyTheBehaviour,
                // R2099 — the same derivation as `listen/endpoints` above, and it
                // is item 512's same-seam residue: the CLIENT arm used to emit
                // `connect[0]` and drop the rest while this said `Expanded`.
                (false, false, true) => {
                    list_key_effect(cfg.connect.len(), selected.map_or(0, |s| s.connect_carried))
                }
                // The storage host only ACCEPTS: a document that also lists
                // `connect/endpoints` beside its storages is told so in these
                // words, which a caller can quote.
                (false, false, false) if selected.map(|s| s.flag) == Some("--storage-host") => {
                    KeyEffect::WithheldFromThisRun(
                        "the storage host dials nothing (it only accepts)",
                    )
                }
                (false, false, false) => {
                    KeyEffect::WithheldFromThisRun("this run's mode dials nothing")
                }
            },
        );
    }
    if named("transport/unicast/max_links") {
        exp.pair(
            "transport/unicast/max_links",
            "--max-links",
            cfg.max_links.to_string(),
            None,
        );
    }
    // R2758 — without this the key was read by the config layer and REACHED
    // NOTHING in the demo: the runner builds its `WzConfig` from
    // `from_init_params`, not from the document, so a value that never becomes
    // argv never becomes behaviour. `every_key_the_reader_calls_honoured_
    // reaches_the_demo_or_is_named_as_dropped` is what said so.
    if named("transport/unicast/max_sessions") {
        exp.pair(
            "transport/unicast/max_sessions",
            "--max-sessions",
            cfg.max_sessions.to_string(),
            None,
        );
    }
    // The bound on each open of an endpoint the node dials, its dial and its handshake: every
    // run-mode that dials holds its opens to it, so it is honoured at any value.
    if named("transport/unicast/open_timeout") {
        exp.pair(
            "transport/unicast/open_timeout",
            "--open-timeout-ms",
            cfg.open_timeout_ms.to_string(),
            None,
        );
    }
    if named("transport/unicast/qos/enabled") {
        exp.presence("transport/unicast/qos/enabled", "--qos", cfg.qos, None);
    }
    if named("transport/unicast/lowlatency") {
        exp.presence(
            "transport/unicast/lowlatency",
            "--lowlatency",
            cfg.lowlatency,
            None,
        );
    }
    if named("transport/unicast/compression/enabled") {
        exp.presence(
            "transport/unicast/compression/enabled",
            "--compression",
            cfg.compression,
            None,
        );
    }
    // The two that reach the WIRE rather than a local policy: `batch_size` and
    // `lease` are InitSyn / OpenSyn fields, so a dropped one is not a setting
    // that failed to apply but a value the peer is told and the operator was
    // not. Unlike the booleans above these are honoured at ANY value, because
    // there is no "off" for them — the file naming the key is the instruction.
    if named("transport/link/tx/batch_size") {
        exp.pair(
            "transport/link/tx/batch_size",
            "--batch-size",
            cfg.batch_size.to_string(),
            None,
        );
    }
    if named("transport/link/tx/lease") {
        exp.pair(
            "transport/link/tx/lease",
            "--lease-ms",
            cfg.lease_ms.to_string(),
            None,
        );
    }
    // The third InitSyn field the file moves: the width of the sequence numbers this node
    // offers. Honoured at any of its four values, for the reason the two above are.
    if named("transport/link/tx/sequence_number_resolution") {
        exp.pair(
            "transport/link/tx/sequence_number_resolution",
            "--sn-resolution",
            String::from(cfg.sn_resolution.zenoh_name()),
            None,
        );
    }
    // R2925 — the queue sizes and the two congestion waits: local policy, not
    // wire values, but honoured at any value for the reason `batch_size` is —
    // there is no "off" for a size or a deadline. One flag per key, because an
    // expansion decides "already typed" by the FLAG, so eight keys sharing one
    // repeatable flag would let one typed size overrule the other seven.
    for (key, _, byte) in wz::runtime_tokio::zenoh_config::TX_QUEUE_SIZE_KEYS {
        if named(key) {
            exp.pair(
                key,
                TX_QUEUE_SIZE_FLAGS[byte as usize],
                cfg.tx_queue.sizes[byte as usize].to_string(),
                None,
            );
        }
    }
    if named("transport/link/tx/queue/congestion_control/drop/wait_before_drop") {
        exp.pair(
            "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
            "--wait-before-drop-us",
            cfg.tx_queue.wait_before_drop_us.to_string(),
            None,
        );
    }
    // R2926 — the cap on how far a droppable fragment chain's deadline grows.
    if named("transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments") {
        exp.pair(
            "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
            "--max-wait-before-drop-fragments-us",
            cfg.tx_queue.max_wait_before_drop_fragments_us.to_string(),
            None,
        );
    }
    if named("transport/link/tx/queue/congestion_control/block/wait_before_close") {
        exp.pair(
            "transport/link/tx/queue/congestion_control/block/wait_before_close",
            "--wait-before-close-us",
            cfg.tx_queue.wait_before_close_us.to_string(),
            None,
        );
    }
    // Whether the sessions coalesce a burst into few frames, honoured at either value: the
    // flag says which, so a named `true` is the behaviour already and a `false` turns it off.
    if named("transport/link/tx/queue/batching/enabled") {
        exp.pair(
            "transport/link/tx/queue/batching/enabled",
            "--tx-batching",
            cfg.tx_queue.batching.to_string(),
            None,
        );
    }
    // The bound the writer holds a stream back for, in the file's milliseconds. The struct holds
    // it in microseconds; one the reader built from a file is a whole number of milliseconds.
    if named("transport/link/tx/queue/batching/time_limit") {
        exp.pair(
            "transport/link/tx/queue/batching/time_limit",
            "--tx-batching-time-limit-ms",
            cfg.tx_queue
                .batching_time_limit_us
                .div_ceil(1_000)
                .to_string(),
            None,
        );
    }
    // When a link's queue takes its batches, honoured at either value for the reason the
    // batching switch is.
    if named("transport/link/tx/queue/allocation/mode") {
        exp.pair(
            "transport/link/tx/queue/allocation/mode",
            "--tx-queue-allocation",
            String::from(cfg.tx_queue.allocation.zenoh_name()),
            None,
        );
    }
    // The largest message a session rejoins from fragments, honoured at any
    // value for the reason the sizes above are.
    if named("transport/link/rx/max_message_size") {
        exp.pair(
            "transport/link/rx/max_message_size",
            "--rx-max-message-size",
            cfg.link_rx.max_message_size.to_string(),
            None,
        );
    }
    // The read storage each stream link pools, honoured at any value for the same reason.
    if named("transport/link/rx/buffer_size") {
        exp.pair(
            "transport/link/rx/buffer_size",
            "--rx-buffer-size",
            cfg.link_rx.buffer_size.to_string(),
            None,
        );
    }
    // R311y844 — the ten keys wz already acted on. Each row is a flag that has
    // been in this binary for rounds, so what changed is not the capability but
    // the ability to ask for it from the file an operator already has. The
    // value-carrying ones honour ANY value (there is no "off" for a path or a
    // timeout, so naming the key IS the instruction); the two booleans follow
    // the rule the rest of this function uses and act only on a named `true`,
    // because acting on a merged default would add a flag to every invocation.
    for (key, flag, value) in [
        ("id", "--zid", cfg.id.as_ref()),
        ("namespace", "--namespace", cfg.namespace.as_ref()),
    ] {
        if named(key) {
            match value {
                Some(value) => {
                    exp.pair(key, flag, value.clone(), None);
                }
                // A key the document names with no value asks for nothing, and
                // asking for nothing is what this node already does.
                None => exp.record(key, KeyEffect::AlreadyTheBehaviour),
            }
        }
    }
    // The certificate material of `transport/link/tls`, which upstream hands to
    // every link that speaks TLS: the `quic/` link's configurator reads the same
    // keys as the `tls/` link's (`io/zenoh-link-commons/src/quic/utils.rs` @
    // `let c = config.transport().link().tls();`), and each built link kind gets
    // its own configuration from them (`io/zenoh-link/src/lib.rs` @
    // `insert_config(LinkKind::Quic, self.quic_inspector.inspect_config(config));`).
    // So one key reaches this binary's flag for EACH link it was built with: the
    // root CA a dial verifies by, `--tls-ca` and `--quic-ca`, and the identity a
    // listener presents, `--tls-cert`/`--tls-key` and `--quic-cert`/`--quic-key`.
    //
    // Each flag is gated on the ENDPOINT SCHEME of its side, which is the third
    // kind of precondition R311y844 had to learn (after a cargo feature and a
    // sibling flag). `--tls-ca` opens its file EAGERLY — measured, as
    // `wz-ap-demo: No such file or directory (os error 2)` out of a `tcp/`
    // connect whose config happened to carry a CA path — and `--quic-ca` is read
    // by the same dial-config builder, so expanding either for a node with no
    // link of its scheme turns a valid config into a node that will not start.
    // The build is asked first: a binary with neither link has no plumbing to
    // hand the material to on any endpoint (`config_keys_the_demo_drops`).
    let names_scheme =
        |endpoints: &[String], scheme: &str| endpoints.iter().any(|e| e.starts_with(scheme));
    for (key, value, [tls_flag, quic_flag], endpoints, absent) in [
        (
            "transport/link/tls/root_ca_certificate",
            cfg.tls_root_ca.as_ref(),
            ["--tls-ca", "--quic-ca"],
            cfg.connect.as_slice(),
            "this node dials no link that verifies by a root CA",
        ),
        (
            "transport/link/tls/listen_certificate",
            cfg.tls_listen_certificate.as_ref(),
            ["--tls-cert", "--quic-cert"],
            cfg.listen.as_slice(),
            "this node listens on no link that presents a certificate",
        ),
        (
            "transport/link/tls/listen_private_key",
            cfg.tls_listen_private_key.as_ref(),
            ["--tls-key", "--quic-key"],
            cfg.listen.as_slice(),
            "this node listens on no link that presents a certificate",
        ),
    ] {
        if !named(key) {
            continue;
        }
        let Some(value) = value else {
            exp.record(key, KeyEffect::AlreadyTheBehaviour);
            continue;
        };
        let effect = match no_sink(key) {
            Some(effect) => effect,
            None => {
                let mut outcomes: Vec<KeyEffect> = Vec::new();
                for (flag, scheme, built) in [
                    (tls_flag, "tls/", cfg!(feature = "tls")),
                    (quic_flag, "quic/", cfg!(feature = "quic")),
                ] {
                    if built && names_scheme(endpoints, scheme) {
                        outcomes.push(exp.decide_pair(flag, value.clone(), None));
                    }
                }
                combined_link_effect(&outcomes, KeyEffect::WithheldFromThisRun(absent))
            }
        };
        exp.record(key, effect);
    }
    // R2593 — the per-link-kind socket buffers, each onto its own
    // `--link-config <kind>#<key>=<n>`. No precondition: upstream renders them
    // into the kind's configuration whether or not the node opens a link of
    // that kind, and a `--link-config` for an unused kind is inert rather than
    // refused, so nothing here can turn a valid file into a node that will not
    // start.
    let buffers = cfg.link_socket_buffers;
    for (key, kind, span_key, value) in [
        (
            "transport/link/tcp/so_rcvbuf",
            "tcp",
            "so_rcvbuf",
            buffers.tcp_so_rcvbuf,
        ),
        (
            "transport/link/tcp/so_sndbuf",
            "tcp",
            "so_sndbuf",
            buffers.tcp_so_sndbuf,
        ),
        (
            "transport/link/tls/so_rcvbuf",
            "tls",
            "so_rcvbuf",
            buffers.tls_so_rcvbuf,
        ),
        (
            "transport/link/tls/so_sndbuf",
            "tls",
            "so_sndbuf",
            buffers.tls_so_sndbuf,
        ),
        // The unixpipe kind's FIFO mode, onto the same flag for the same reason: upstream
        // renders it whether or not the node opens a unixpipe link.
        (
            "transport/link/unixpipe/file_access_mask",
            "unixpipe",
            "file_mask",
            cfg.unixpipe_file_access_mask,
        ),
    ] {
        if named(key) {
            match value {
                Some(value) => exp.link_config(key, kind, span_key, value.to_string()),
                None => exp.record(key, KeyEffect::AlreadyTheBehaviour),
            }
        }
    }
    // The expiry teardown, onto `--link-config <kind>#close_link_on_expiration=true` for each
    // kind upstream renders it under: the tls, quic and quic-datagram inspectors all read the one
    // key. No precondition, for the reason the buffers take none. A named `false` is what an
    // absent layer already means, as upstream's own default is `false`.
    if named("transport/link/tls/close_link_on_expiration") {
        match cfg.tls_close_link_on_expiration {
            Some(true) => exp.link_config_kinds(
                "transport/link/tls/close_link_on_expiration",
                &["tls", "quic", "quic-datagram"],
                "close_link_on_expiration",
                String::from("true"),
            ),
            _ => exp.record(
                "transport/link/tls/close_link_on_expiration",
                KeyEffect::AlreadyTheBehaviour,
            ),
        }
    }
    // The millisecond keys, each gated on the PRECONDITION its flag carries.
    //
    // R311y844 measured this rather than assuming it, and the measurement
    // changed the round: four of the ten flags exit(2) when their precondition
    // is unmet — `--scout-timeout-ms requires --scout`, `--query-timeout-ms
    // requires --query`, and the two feature ones — so a first cut that emitted
    // them unconditionally turned an operator's VALID stock config into a node
    // that refuses to start, which is strictly worse than the "reported and
    // ignored" it replaced. Those rejections exist for a HAND-TYPED flag, where
    // silence would lose an instruction the operator gave directly; a key that
    // arrives inside a file full of keys wz cannot all act on is the opposite
    // case, and the honest answer there is to leave the flag off.
    // R2091 (open-debt item 508) — and withholding the flag is no longer
    // SILENT. Each precondition names itself into the key's verdict, so a key
    // this run has nothing to parse is reported as read-and-not-applied with
    // the reason attached, rather than reported applied while reaching nothing.
    let preconditioned: [(&str, &str, Option<u64>, Option<KeyEffect>); 3] = [
        (
            "queries_default_timeout",
            "--query-timeout-ms",
            cfg.queries_default_timeout_ms,
            (!exp.typed("--query"))
                .then_some(KeyEffect::WithheldFromThisRun("this run has no --query")),
        ),
        (
            "routing/interests/timeout",
            "--interest-timeout",
            cfg.interests_timeout_ms,
            no_sink("routing/interests/timeout"),
        ),
        (
            "scouting/timeout",
            "--scout-timeout-ms",
            cfg.scouting_timeout_ms,
            (!exp.typed("--scout"))
                .then_some(KeyEffect::WithheldFromThisRun("this run does not scout")),
        ),
    ];
    for (key, flag, value, blocked) in preconditioned {
        if named(key) {
            match value {
                Some(value) => {
                    exp.pair(key, flag, value.to_string(), blocked);
                }
                None => exp.record(key, KeyEffect::AlreadyTheBehaviour),
            }
        }
    }
    // R311y846 — whether the node is FINDABLE (`scouting/multicast/listen`).
    // Decided BEFORE the socket keys below, because it is one of their
    // preconditions: the group an operator names applies to answering as much as
    // to asking, and a config carrying `listen: true` alongside `address:` must
    // expand to both flags or to neither.
    //
    // Its own precondition is `--peer`, mirroring `--scout`'s: the responder is
    // spawned from `run_peer`'s advertise seam, so the flag is read there and
    // nowhere else, and emitting it into another mode would hand the binary an
    // argument it exits(2) on. The `cfg!` guard is the R311y844 rule — a key
    // whose sink is compiled out must not turn a valid stock config into a node
    // that refuses to start.
    //
    // R311y849 — the `--peer` precondition is met by the command line OR by
    // `added`, and the fix is not cosmetic. `--peer` is what the ROLE expansion
    // above emits for a `mode: "peer"` file, so before this round the key was
    // honoured only when the operator ALSO typed the role — and the invocation a
    // drop-in actually performs is `wz-ap-demo --config their.json5` and nothing
    // else. Measured by a test written against the old code: that invocation
    // expanded to `["--peer", …, "--connect", …]` with no `--scout-listen`, so
    // the node R311y846 made findable came up invisible on precisely the path
    // R311y846 exists to serve. `--scout` needs no such treatment: it is a role
    // the expansion never emits, so only a typed one can exist.
    //
    // R2089 (open-debt item 222) — and the precondition is now `--peer` OR
    // `--router-hat`, because THIS ROUND made the second one true. The sentence
    // above ("the flag is read there and nowhere else") was a statement about
    // `run_peer` owning the only responder spawn; `run_router_hat` owns one too
    // now, so leaving the precondition at `--peer` would have left a comment
    // that lies about the code beside it and, worse, kept the ROUTER — the role
    // a stock client's `autoconnect` default actually asks for — unfindable on
    // the one invocation a drop-in performs. Measured before it was changed: a
    // `--router-hat` on the command line plus a file carrying `listen: true`
    // expanded to `argv += []` while REPORTING the key APPLIED.
    //
    // R2091 (open-debt item 508) — and `added` can now carry `--router-hat`,
    // which is what makes a `mode: "router"` drop-in findable. Before this round
    // the role expansion could only ever put `--peer` there, so a stock ROUTER
    // config met this precondition in NO invocation at all: the sentence that
    // used to stand here said `--router-hat` is only ever typed, and that was
    // true because `mode: "router"` mapped to `--router`.
    // R2145 (open-debt item 209) — THE MASTER SWITCH, which upstream reads
    // BEFORE any of the three directions below.
    //
    // `scouting/multicast/enabled` was the one key in
    // `config_keys_the_demo_drops` with no sink AT ALL — not a sink compiled
    // out, a sink that was never written. The reason recorded there was that
    // the demo's `--scout` is a ROLE ("discover instead of dialling") while the
    // key is about REACHABILITY, and mapping one onto the other would rewrite
    // the operator's topology. That reasoning is right about `--scout` and it
    // does not reach the keys the FILE asks for, which is where upstream puts
    // the switch: `zenoh/src/net/runtime/orchestrator.rs:213` calls
    // `start_scout(listen, autoconnect, addr, ifaces)` only `if scouting`,
    // where `scouting` is this key (`:197`). So upstream's `listen`,
    // `autoconnect`, `address` and `interface` are INERT under
    // `enabled: false`, and wz expanded them anyway: a stock document carrying
    // `enabled: false` beside `listen: true` produced a node that joined the
    // group and answered beacons. That is a parity defect, not a missing
    // convenience.
    //
    // It withholds what the FILE asks for and never what the operator TYPED.
    // A typed `--scout` stays a role this expansion does not touch, and the
    // socket keys below follow `scouting`, which counts a typed flag as well as
    // an expanded one — so an operator who asks for discovery still gets their
    // own group rather than a silently defaulted one.
    let multicast_scouting_off = (!cfg.multicast_scouting).then_some(
        KeyEffect::WithheldFromThisRun("this document disables multicast scouting"),
    );
    // A `--connect` run is in the set for the client, which answers Scouts as a
    // stock client does (`scouting/multicast/listen`, default true): the one-shot
    // client starts the responder once its session is open. A `--peer` or
    // `--router-hat` that also dials carries `--connect` and was in the set
    // already, so the only run this adds is the client.
    let role_answers_scouts =
        exp.rest.iter().chain(exp.added.iter()).any(|a| {
            a == "--peer" || a == "--client-node" || a == "--router-hat" || a == "--connect"
        });
    // The switch withholds a direction that ASKS for something. `listen: false`
    // asks for nothing -- it is what the absent flag already means -- and
    // reporting it as withheld would answer a question the operator did not
    // ask, on a document where they were precise. Measured on the drop-in
    // fixture, which carries `enabled: false` and `listen: false` together:
    // without this filter the key's verdict moved from `AlreadyTheBehaviour`
    // into the unapplied half, which is a worse report, not a better one.
    let listen_wanted = cfg.scout_multicast_listen == Some(true);
    let listen_blocked = no_sink("scouting/multicast/listen")
        .or(multicast_scouting_off.filter(|_| listen_wanted))
        .or_else(|| {
            (!role_answers_scouts).then_some(KeyEffect::WithheldFromThisRun(
                "this run's mode answers no scouts",
            ))
        });
    let listen_expanded = named("scouting/multicast/listen")
        && exp.presence(
            "scouting/multicast/listen",
            "--scout-listen",
            listen_wanted,
            listen_blocked,
        ) == KeyEffect::Expanded;
    // R311y845 — WHERE the node looks for its peers. Same precondition as
    // `scouting/timeout` above (`--scout` on the command line), because the
    // three flags carry the same one: a scouting socket is an instruction to a
    // node that is scouting, and the demo rejects it otherwise. R311y846 widened
    // "is scouting" to include the answering direction, which joins the same
    // socket.
    // R2141 (open-debt item 223) — `scouting/multicast/autoconnect` and its
    // `_strategy`. Decided BEFORE the socket keys for the reason `listen` is: this
    // is a third direction that joins the same group, so a document carrying
    // `autoconnect` alongside `address:` must expand to both flags or to neither.
    //
    // Its precondition is `--peer`, and ONLY `--peer` — narrower than
    // `--scout-listen`'s `--peer` OR `--router-hat`. That is upstream's own shape
    // rather than an omission: a router's `scouting.multicast.autoconnect`
    // default is the EMPTY set (`DEFAULT_CONFIG.json5`: `router: []`), and wz's
    // `--router-hat` passes `dial_intents: None` for the matching reason, so the
    // flag would reach a run mode with nowhere to post an intent.
    //
    // Checked against `rest` AND `added`, which is R311y849's rule and the whole
    // drop-in case: the file supplies the role for `wz-ap-demo --config
    // their.json5`, and that `--peer` never appears on the command line.
    let role_dials_discoveries = exp
        .rest
        .iter()
        .chain(exp.added.iter())
        .any(|a| a == "--peer");
    let autoconnect_blocked = no_sink("scouting/multicast/autoconnect")
        .or(multicast_scouting_off)
        .or_else(|| {
            (!role_dials_discoveries).then_some(KeyEffect::WithheldFromThisRun(
                "this run's mode dials no discovered node",
            ))
        });
    let autoconnect_expanded = named("scouting/multicast/autoconnect")
        && match cfg.scout_multicast_autoconnect {
            Some(matcher) => {
                exp.pair(
                    "scouting/multicast/autoconnect",
                    "--scout-autoconnect",
                    // `none` is the flag's spelling of the EMPTY set, which is a
                    // real instruction (`autoconnect: []`) and not an absent key.
                    // Rendered through the same role names the parser matches, so
                    // the two directions cannot disagree about a spelling.
                    render_autoconnect_roles(matcher),
                    autoconnect_blocked,
                ) == KeyEffect::Expanded
            }
            // A key named with no value asks for nothing, and asking for nothing
            // is what this node already does.
            None => {
                exp.record(
                    "scouting/multicast/autoconnect",
                    KeyEffect::AlreadyTheBehaviour,
                );
                false
            }
        };
    if named("scouting/multicast/autoconnect_strategy") {
        // The strategy's precondition is the MATCHER's flag, not the run mode:
        // `main` refuses `--scout-autoconnect-strategy` without
        // `--scout-autoconnect`, because a tie-break for a policy that admits
        // nobody selects nothing. So a document naming only `_strategy` — which a
        // stock file routinely does, since upstream defaults both — expands to
        // nothing rather than to a refusal.
        let blocked = no_sink("scouting/multicast/autoconnect_strategy")
            .or(multicast_scouting_off)
            .or_else(|| {
                (!autoconnect_expanded).then_some(KeyEffect::WithheldFromThisRun(
                    "this run installs no multicast autoconnect policy",
                ))
            });
        match cfg.scout_multicast_autoconnect_strategy {
            Some(strategy) => {
                exp.pair(
                    "scouting/multicast/autoconnect_strategy",
                    "--scout-autoconnect-strategy",
                    // Rendered in the flag's OWN spelling and re-parsed by
                    // `parse_scout_autoconnect` downstream on purpose, the
                    // `--connect-retry` discipline: that parser is the single
                    // place the acceptance policy lives.
                    strategy.to_config_str(),
                    blocked,
                );
            }
            None => exp.record(
                "scouting/multicast/autoconnect_strategy",
                KeyEffect::AlreadyTheBehaviour,
            ),
        }
    }
    let scouting = exp.typed("--scout")
        || exp.typed("--scout-listen")
        || exp.typed("--scout-autoconnect")
        || listen_expanded
        || autoconnect_expanded;
    const NO_SCOUT_SOCKET: &str = "this run neither asks for nor answers scouts";
    for (key, flag, value) in [
        (
            "scouting/multicast/address",
            "--scout-addr",
            cfg.scout_multicast_address.clone(),
        ),
        (
            "scouting/multicast/interface",
            "--scout-iface",
            cfg.scout_multicast_interface.clone(),
        ),
        (
            "scouting/multicast/ttl",
            "--scout-ttl",
            cfg.scout_multicast_ttl.map(|t| t.to_string()),
        ),
    ] {
        if named(key) {
            match value {
                Some(value) => {
                    // R2145 (item 209) — the master switch reaches the socket
                    // keys too, and upstream is why: all four arguments of
                    // `start_scout(listen, autoconnect, addr, ifaces)` are
                    // behind the same `if scouting`. A document that says
                    // `enabled: false` and then names an address is asking for
                    // a group it has just refused, and emitting the flag would
                    // join it.
                    let blocked = multicast_scouting_off.or_else(|| {
                        (!scouting).then_some(KeyEffect::WithheldFromThisRun(NO_SCOUT_SOCKET))
                    });
                    exp.pair(key, flag, value, blocked);
                }
                None => exp.record(key, KeyEffect::AlreadyTheBehaviour),
            }
        }
    }
    // R311y849 — `connect/retry` -> `--connect-retry <init>,<max>,<factor>`.
    //
    // The precondition is a run mode that RE-DIALS. Two of the three own a
    // connect list unconditionally — `--peer` and `--router-hat` both re-dial a
    // refused member on this schedule — and R2158 adds the third, which is not
    // a mode but a LIFECYCLE: a `--connect` client re-dials only under
    // `--reconnect`, whose supervisor R2158 wired to this same key (open-debt
    // item 230). The one-shot `--connect` client is covered too: it was left
    // out as a node that "dials once and never again", which is true only of
    // the client DEFAULT. Upstream's client runs a startup connect phase
    // (`start_client` -> `connect_peers`), and once `connect/timeout_ms` is
    // non-zero that phase re-dials on this schedule until the budget is spent.
    // The one-shot run now owns that phase (`run_demo`'s `connect_phase`), so
    // the schedule has a sink there.
    //
    // The `cfg!` guard R311y849 wrote here is GONE with the parser's own: the
    // client supervisor is ungated, so every build has a sink and there is no
    // longer a feature set this key must be dropped for.
    // The precondition is checked against the command line AND `added`, and the
    // second half is the whole drop-in case: when the operator names no role the
    // FILE supplies one, and that `--peer` / `--connect` is pushed into `added`
    // above — it never appears in `rest`. A test that looked only at what was
    // typed would withhold the flag from `wz-ap-demo --config their.json5` and
    // nothing else, which is the single invocation this path exists for.
    // Measured, by a test written before the fix: the config-only expansion came
    // out `["--peer", …, "--connect", …]` with no schedule at all.
    //
    // `--reconnect` itself is read from `rest` ALONE and not from `added`, and
    // that is a fact rather than an oversight: it is an application lifecycle
    // flag with no zenoh config key behind it, so this expansion has no site
    // that emits it and never will. `flag_precondition_gate.py` derives exactly
    // that and reports it as `no site`.
    let re_dials = |a: &String| {
        a == "--peer" || a == "--client-node" || a == "--router-hat" || a == "--connect"
    };
    let dials = exp.rest.iter().chain(exp.added.iter()).any(re_dials);
    if named("connect/retry") {
        let blocked = no_sink("connect/retry").or_else(|| {
            (!dials).then_some(KeyEffect::WithheldFromThisRun(
                "this run's mode never re-dials",
            ))
        });
        match cfg.connect_retry {
            // Rendered in the flag's own three-comma-separated spelling, and
            // re-parsed by `parse_connect_retry` downstream on purpose: that
            // parser is the single place the acceptance POLICY lives (a factor
            // below 1.0 is refused there and nowhere else), so a config file
            // reaches the same boundary a command line does.
            Some(retry) => {
                exp.pair(
                    "connect/retry",
                    "--connect-retry",
                    format!(
                        "{},{},{}",
                        retry.period_init_ms, retry.period_max_ms, retry.period_increase_factor
                    ),
                    blocked,
                );
            }
            None => exp.record("connect/retry", KeyEffect::AlreadyTheBehaviour),
        }
    }
    // R2159 (open-debt item 229) — the connection-retry LIFECYCLE reaches the
    // two MESH run-modes, which are the wz hosts that own a bind phase and a
    // dial phase together.
    //
    // The precondition is NARROWER than `connect/retry`'s above, and the
    // narrowing is the honest half of this round rather than a shortfall left
    // unsaid. `exit_on_failure: false` means "come up anyway", which is only an
    // instruction on a node that has something else to come up as — upstream's
    // own reason for the asymmetric defaults (`crate::startup_phase`'s module
    // doc has the table). A client has no listener to survive a refused dial,
    // and upstream's client connect (`connect_peers_single_link`) never reads
    // `exit_on_failure` at all, so for a client that key is withheld as a flag
    // that would change nothing.
    //
    // `connect/timeout_ms` is NOT narrowed that way any more. A
    // one-shot `--connect` client runs upstream's client startup phase, and the
    // budget is what decides whether that phase re-dials: `0`, the client
    // default, is one attempt; `-1` or a positive bound keeps dialing.
    // R2948 — a `--connect --reconnect` client too: its supervisor governs the
    // re-dials after an established link is lost, and its FIRST open runs the
    // same startup phase a one-shot client does.
    let has_phases = |a: &String| a == "--peer" || a == "--client-node" || a == "--router-hat";
    let mesh = exp.rest.iter().chain(exp.added.iter()).any(has_phases);
    let not_a_mesh_run = (!mesh).then_some(KeyEffect::WithheldFromThisRun(
        "this run's mode has no startup phase to bound",
    ));
    let client = exp
        .rest
        .iter()
        .chain(exp.added.iter())
        .any(|a| a == "--connect");
    let no_connect_phase = (!mesh && !client).then_some(KeyEffect::WithheldFromThisRun(
        "this run's mode has no startup connect phase to bound",
    ));
    if named("connect/timeout_ms") {
        let blocked = no_sink("connect/timeout_ms").or(no_connect_phase);
        match cfg.connect_timeout_ms {
            Some(budget) => {
                exp.pair(
                    "connect/timeout_ms",
                    "--connect-timeout",
                    budget.as_ms().to_string(),
                    blocked,
                );
            }
            None => exp.record("connect/timeout_ms", KeyEffect::AlreadyTheBehaviour),
        }
    }
    if named("connect/exit_on_failure") {
        let blocked = no_sink("connect/exit_on_failure").or(not_a_mesh_run);
        match cfg.connect_exit_on_failure {
            Some(exit) => {
                exp.pair(
                    "connect/exit_on_failure",
                    "--connect-exit-on-failure",
                    exit.to_string(),
                    blocked,
                );
            }
            None => exp.record("connect/exit_on_failure", KeyEffect::AlreadyTheBehaviour),
        }
    }
    // R2950 — the peer's START WINDOW. Upstream's `start_peer` alone waits for
    // its peers (a router's and a client's start do not), so the precondition
    // is a `--peer` run, typed or supplied by the file.
    let peer_run = exp
        .rest
        .iter()
        .chain(exp.added.iter())
        .any(|a| a == "--peer");
    let not_a_peer_run = (!peer_run).then_some(KeyEffect::WithheldFromThisRun(
        "only a peer's startup waits for its peers",
    ));
    if named("scouting/delay") {
        let blocked = no_sink("scouting/delay").or(not_a_peer_run);
        match cfg.scouting_delay_ms {
            Some(ms) => {
                exp.pair(
                    "scouting/delay",
                    "--scouting-delay",
                    ms.to_string(),
                    blocked,
                );
            }
            None => exp.record("scouting/delay", KeyEffect::AlreadyTheBehaviour),
        }
    }
    if named("open/return_conditions/connect_scouted") {
        let blocked = no_sink("open/return_conditions/connect_scouted").or(not_a_peer_run);
        match cfg.open_connect_scouted {
            Some(scouted) => {
                exp.pair(
                    "open/return_conditions/connect_scouted",
                    "--connect-scouted",
                    scouted.to_string(),
                    blocked,
                );
            }
            None => exp.record(
                "open/return_conditions/connect_scouted",
                KeyEffect::AlreadyTheBehaviour,
            ),
        }
    }
    // Item 751 (step 7d-2) — the south PARTITION. Upstream builds the partition's
    // hats whatever the node's mode (`zenoh/src/net/routing/gateway.rs` @
    // `GatewaySouthConf::Custom(subregions) => {`) and runs its rules on every
    // Open, a client's included: the bound they give the remote rides the Open
    // (`zenoh/src/net/runtime/mod.rs` @
    // `move |p| region::compute_transient_bound_of(&p, &config)`), and a router
    // they would make a subregion of a non-router fails the handshake
    // (`zenoh/src/net/runtime/region.rs` @
    // `if peer.whatami.is_router() && !config.mode().is_router() {`).
    // So the sinks are the region-hat forwarder of `--peer`, `--client-node` and
    // `--router-hat`, and the one session of a one-shot `--connect` client, which
    // announces the same bound on its Open. A `--reconnect` client's supervisor
    // reopens without a partition and every other run mode holds none, and `main`
    // refuses the flag on each by name. The preset is upstream's shipped value
    // and what the flag's absence means, so a document stating it asks for the
    // behaviour the node already has.
    if named("gateway/south") {
        let no_partition_holder = if mesh {
            None
        } else if client && exp.typed("--reconnect") {
            Some(KeyEffect::WithheldFromThisRun(
                "a --reconnect client reopens its link without a partition",
            ))
        } else if client {
            None
        } else {
            Some(KeyEffect::WithheldFromThisRun(
                "only a --peer, --client-node, --router-hat or --connect node places its \
                 remotes by a partition",
            ))
        };
        let blocked = no_sink("gateway/south").or(no_partition_holder);
        if cfg.gateway_south == wz::runtime_tokio::region_partition::SouthPartition::Auto {
            exp.record("gateway/south", KeyEffect::AlreadyTheBehaviour);
        } else {
            exp.pair(
                "gateway/south",
                "--gateway-south",
                wz::runtime_tokio::zenoh_config::gateway_south_json(&cfg.gateway_south),
                blocked,
            );
        }
    }
    if named("listen/retry") {
        let blocked = no_sink("listen/retry").or(not_a_mesh_run);
        match cfg.listen_retry {
            // Rendered in the flag's own spelling and re-parsed downstream, for
            // `connect/retry`'s reason: `parse_retry_schedule` is the single
            // place the acceptance POLICY lives, so a file reaches the same
            // boundary a command line does.
            Some(retry) => {
                exp.pair(
                    "listen/retry",
                    "--listen-retry",
                    format!(
                        "{},{},{}",
                        retry.period_init_ms, retry.period_max_ms, retry.period_increase_factor
                    ),
                    blocked,
                );
            }
            None => exp.record("listen/retry", KeyEffect::AlreadyTheBehaviour),
        }
    }
    if named("listen/timeout_ms") {
        let blocked = no_sink("listen/timeout_ms").or(not_a_mesh_run);
        match cfg.listen_timeout_ms {
            Some(budget) => {
                exp.pair(
                    "listen/timeout_ms",
                    "--listen-timeout",
                    budget.as_ms().to_string(),
                    blocked,
                );
            }
            None => exp.record("listen/timeout_ms", KeyEffect::AlreadyTheBehaviour),
        }
    }
    if named("listen/exit_on_failure") {
        let blocked = no_sink("listen/exit_on_failure").or(not_a_mesh_run);
        match cfg.listen_exit_on_failure {
            Some(exit) => {
                exp.pair(
                    "listen/exit_on_failure",
                    "--listen-exit-on-failure",
                    exit.to_string(),
                    blocked,
                );
            }
            None => exp.record("listen/exit_on_failure", KeyEffect::AlreadyTheBehaviour),
        }
    }
    // R2063 (open-debt item 214) — `routing/peer/mode` reaches the flag that
    // implements it.
    //
    // Emitted only for the value that differs from an absent `--peer-mode`
    // (`linkstate` since R2896, below): adding the flag for the default would put a
    // word on the command line that changes nothing, and R311y844's rule for
    // this expansion is that an added flag is a DIFFERENCE the file asked for.
    // Withheld when the operator typed the flag, on the same rule every arm
    // here follows -- an explicit argv beats a file. A file that STATES the
    // default therefore reads as already-the-behaviour rather than as expanded,
    // which is the honest verdict for it.
    // R2633 — `routing/router/linkstate/transport_weights` reaches the flag that
    // implements it, on the ROUTER-HAT run mode alone.
    //
    // The key is a router's, and a node this file selects as a peer or a client
    // has no routers network to weight — so for those the honest verdict is
    // `NotTheRoleTheseEndpointsSelect`, the same one `mode` uses when the file's
    // role and the endpoints disagree. An EMPTY list is `AlreadyTheBehaviour`:
    // it is what an unset key already means, and emitting nothing for it is not
    // a key that failed to reach the node.
    // A build without the router hat has no parser for the flag and no routers
    // network to weight, so the key is DROPPED there (the `no_sink` row) rather
    // than expanded into a refusal — the `scouting/multicast/listen` shape.
    #[cfg(not(feature = "router-hat-router"))]
    if named("routing/router/linkstate/transport_weights") {
        exp.record(
            "routing/router/linkstate/transport_weights",
            KeyEffect::NoSinkInThisBuild,
        );
    }
    #[cfg(feature = "router-hat-router")]
    if named("routing/router/linkstate/transport_weights") {
        let is_router_hat = selected.map(|s| s.flag) == Some("--router-hat");
        if !is_router_hat {
            exp.record(
                "routing/router/linkstate/transport_weights",
                KeyEffect::NotTheRoleTheseEndpointsSelect,
            );
        } else if cfg.router_transport_weights.is_empty() {
            exp.record(
                "routing/router/linkstate/transport_weights",
                KeyEffect::AlreadyTheBehaviour,
            );
        } else {
            exp.router_link_weights(
                "routing/router/linkstate/transport_weights",
                &cfg.router_transport_weights,
                no_sink("routing/router/linkstate/transport_weights"),
            );
        }
    }
    // R2896 (open-debt item 751, rules 8d+8e) — the expansion now runs the
    // other way: `peer-to-peer` is what an absent `--peer-mode` means, so it
    // is the file stating the default, and `linkstate` is the difference that
    // earns the flag. Both mesh run-modes read it (`args::parse_peer_mode`).
    if named("routing/peer/mode") {
        if !cfg.peer_linkstate {
            exp.record("routing/peer/mode", KeyEffect::AlreadyTheBehaviour);
        } else {
            exp.pair(
                "routing/peer/mode",
                "--peer-mode",
                String::from("linkstate"),
                None,
            );
        }
    }
    if named("transport/multicast/qos/enabled") {
        exp.presence(
            "transport/multicast/qos/enabled",
            "--multicast-qos",
            cfg.multicast_qos,
            no_sink("transport/multicast/qos/enabled"),
        );
    }
    // The cap on a group's members, which the router-hat's group face holds. Expanded at any
    // value, upstream's 1000 included: the face grows its table to whatever cap it is given.
    if named("transport/multicast/max_sessions") {
        exp.pair(
            "transport/multicast/max_sessions",
            "--multicast-max-sessions",
            cfg.multicast_max_sessions.to_string(),
            no_sink("transport/multicast/max_sessions"),
        );
    }
    if named("transport/shared_memory/enabled") {
        exp.presence(
            "transport/shared_memory/enabled",
            "--shm",
            cfg.shared_memory,
            None,
        );
    }
    // R2112 (open-debt items 102 + 210) — `timestamping/enabled` reaches the
    // node that stamps.
    //
    // Emitted only when the file's answer DIFFERS from what this node's role
    // already does, on the `routing/peer/mode` rule above: an added flag is a
    // DIFFERENCE the file asked for, and a file that states zenoh's own default
    // is already-the-behaviour. The comparison is against the SHIPPED map
    // resolved for the run-mode this expansion selected, because that is the
    // map the node will run with absent a flag — `{ router: true, peer: false,
    // client: false }` (`DEFAULT_CONFIG.json5:206`), so the same document says
    // something different to a `--router-hat` than to a `--peer`.
    // R2203 (open-debt item 220) — the NO-SINK verdict is taken FIRST, and it
    // has to be: three of the four branches below emit no flag at all, and
    // `blocked` is consulted only by the one that does. Without `time-hlc` this
    // key reaches nothing on ANY branch — `NodeHlc` is zero-sized and
    // `is_stamping()` is false, so neither the flagged difference nor the
    // un-flagged default stamps — which makes `AlreadyTheBehaviour` a false
    // verdict there rather than a milder one. See the row in
    // `config_keys_the_demo_drops` for how that was measured.
    // R2568 — the dictionary's decision site. It has no flag branch to sit in
    // front of, because this binary has no auth plane at all, so the verdict is
    // the whole site rather than a guard on one.
    //
    // Routed through `no_sink` rather than recording the verdict directly: that
    // closure reads `config_keys_the_demo_drops()`, so the site and the list
    // stay bound. Give the demo a real sink later and drop the list row, and
    // this stops speaking — which the other direction of
    // `every_key_this_build_drops_is_told_so_by_the_site_that_decides_it`
    // catches, instead of leaving a site that lies about a key it no longer
    // describes.
    if named("transport/auth/usrpwd/dictionary_file") {
        if let Some(effect) = no_sink("transport/auth/usrpwd/dictionary_file") {
            exp.record("transport/auth/usrpwd/dictionary_file", effect);
        }
    }
    // The dictionary's initiator-side siblings, decided the same way for the same reason: this
    // binary has no auth plane, so a file that states a user and password is told, per key, that
    // this binary dials without them.
    if named("transport/auth/usrpwd/user") {
        if let Some(effect) = no_sink("transport/auth/usrpwd/user") {
            exp.record("transport/auth/usrpwd/user", effect);
        }
    }
    if named("transport/auth/usrpwd/password") {
        if let Some(effect) = no_sink("transport/auth/usrpwd/password") {
            exp.record("transport/auth/usrpwd/password", effect);
        }
    }
    // The mutual-TLS half of the tls block, the link-protocol whitelist and the QoS overwrite
    // rules: the reader takes them to a C ABI session and a router node, and this binary has no
    // flag for any of them (its TLS flags are --tls-ca, --tls-cert and --tls-key, and its
    // interceptor flags carry no QoS), so a file that states one is told, per key, that this
    // binary runs without it.
    for key in [
        "transport/link/tls/connect_certificate",
        "transport/link/tls/connect_private_key",
        "transport/link/tls/enable_mtls",
        "transport/link/tls/verify_name_on_connect",
        "transport/link/protocols",
        "qos/network",
    ] {
        if named(key) {
            if let Some(effect) = no_sink(key) {
                exp.record(key, effect);
            }
        }
    }
    // R2650 — `low_pass_filter`'s decision site, and the shape is the dictionary's
    // for a DIFFERENT reason worth keeping apart. There the plane is absent; here
    // the plane exists and `--max-payload` is a real sink, but it takes one global
    // cap with no selector while upstream's key is a LIST of filters each with its
    // own key expressions, kinds, flows and subject axes. No argv states that, so
    // the startup path cannot carry the document.
    //
    // Routed through `no_sink` for the binding reason above: teach the demo a flag
    // that can express a filter list, drop the list row, and this site stops
    // speaking rather than lying about a key it no longer describes.
    if named("low_pass_filter") {
        if let Some(effect) = no_sink("low_pass_filter") {
            exp.record("low_pass_filter", effect);
        }
    }
    // R2651 — `downsampling`'s decision site, shaped like its sibling's and
    // routed through `no_sink` for the same binding reason: teach the demo a flag
    // that can state a rule LIST and this site stops speaking rather than lying
    // about a key it no longer describes.
    if named("downsampling") {
        if let Some(effect) = no_sink("downsampling") {
            exp.record("downsampling", effect);
        }
    }
    // R2652 — the five `access_control/*` keys, one decision site each and all
    // five routed through `no_sink` for the binding reason above.
    //
    // ⚠ ONE LOOP, NOT ONE SITE, because the five have one verdict and one
    // reason: this binary's only ACL flag is `--acl-deny <keyexpr>`, which
    // states a DENY list against every peer, and upstream's subtree is named
    // rules joined to named subjects by named policies. Nothing in that argv
    // can express a rule's flow set, its message kinds, or a subject at all, so
    // no expansion exists for any of them — including the two scalars, because
    // `enabled` and `default_permission` would be expanding a policy the other
    // three keys could not state.
    //
    // NOT "reaches nothing": the reader honours all five and `apply_one_key`
    // has an arm for each. What they do not reach is this binary's STARTUP flag
    // path, which is what this list is for.
    for key in [
        "access_control/default_permission",
        "access_control/enabled",
        "access_control/policies",
        "access_control/rules",
        "access_control/subjects",
    ] {
        if named(key) {
            if let Some(effect) = no_sink(key) {
                exp.record(key, effect);
            }
        }
    }
    // R2627 — the pubkey identity's decision site, shaped like the dictionary's
    // and for its reason: no auth plane, so no flag branch to guard, and the
    // verdict is the whole site. One loop over the four rather than four copies,
    // because they share a sink (none) and a verdict; routed through `no_sink`
    // so the site stays bound to `config_keys_the_demo_drops`.
    for key in [
        "transport/auth/pubkey/private_key_file",
        "transport/auth/pubkey/private_key_pem",
        "transport/auth/pubkey/public_key_file",
        "transport/auth/pubkey/public_key_pem",
    ] {
        if named(key) {
            if let Some(effect) = no_sink(key) {
                exp.record(key, effect);
            }
        }
    }
    if named("timestamping/enabled") && no_sink("timestamping/enabled").is_some() {
        exp.record("timestamping/enabled", KeyEffect::NoSinkInThisBuild);
    } else if named("timestamping/enabled") {
        // The role this node will ANNOUNCE: what the operator typed, else what
        // the endpoints selected. Not `cfg.mode` — that is the role the FILE
        // claims, and the two come apart exactly where `mode`'s own verdict
        // above reports `OverriddenOnTheCommandLine`.
        let run_role = typed_role.map(|(_, r)| r).or(selected.map(|s| s.role));
        match run_role {
            // The file resolved its per-role table for a role this run does not
            // play, so the boolean in `cfg.timestamping` answers a question
            // nobody asked. Withheld rather than expanded: emitting it would
            // hand the node the OTHER role's policy.
            Some(role) if role != cfg.mode => exp.record(
                "timestamping/enabled",
                KeyEffect::WithheldFromThisRun(
                    "the document resolves this key for a role this run does not announce",
                ),
            ),
            Some(role) => {
                let shipped =
                    wz::runtime_tokio::node_clock::TimestampingEnabled::default().get(role);
                if cfg.timestamping == shipped {
                    exp.record("timestamping/enabled", KeyEffect::AlreadyTheBehaviour);
                } else {
                    exp.pair(
                        "timestamping/enabled",
                        "--timestamping",
                        cfg.timestamping.to_string(),
                        None,
                    );
                }
            }
            None => exp.record(
                "timestamping/enabled",
                KeyEffect::WithheldFromThisRun("this run selects no run-mode to stamp on"),
            ),
        };
    }
    // R2626 — the section's SECOND key, and it is deliberately much shorter than
    // the arm above. `enabled` needs all that role machinery because upstream
    // resolves it against the node's `whatami`; this one upstream reads ONCE, so
    // there is no run-role to agree with and nothing to withhold on. Inventing a
    // role check here would be mirroring the sibling's shape rather than
    // upstream's semantics.
    if named("timestamping/drop_future_timestamp")
        && no_sink("timestamping/drop_future_timestamp").is_some()
    {
        exp.record(
            "timestamping/drop_future_timestamp",
            KeyEffect::NoSinkInThisBuild,
        );
    } else if named("timestamping/drop_future_timestamp") {
        // `false` is upstream's shipped default, so a document stating it asks
        // for the behaviour the node already has.
        if !cfg.drop_future_timestamp {
            exp.record(
                "timestamping/drop_future_timestamp",
                KeyEffect::AlreadyTheBehaviour,
            );
        } else {
            exp.pair(
                "timestamping/drop_future_timestamp",
                "--drop-future-timestamp",
                cfg.drop_future_timestamp.to_string(),
                None,
            );
        }
    }
    // R2145 (unregistered open-debt item 209) — the switch's own line, and it
    // is no longer `NoSinkInThisBuild`.
    //
    // What stood here said this key is reachability rather than a role, that
    // the demo's `--scout` is a role, and that mapping one onto the other would
    // rewrite the operator's topology. All three sentences are true and none of
    // them is about the keys the FILE asks for, which is where upstream puts
    // the switch: `orchestrator.rs:213` calls `start_scout(listen, autoconnect,
    // addr, ifaces)` only `if scouting`. The four directions above now read it,
    // so the key reaches behaviour in EVERY build and the verdict here is what
    // that behaviour amounts to for the key itself.
    //
    // `AlreadyTheBehaviour` and not `Expanded`: it carries no flag in either
    // direction. `true` is what this binary does when a direction asks, and
    // `false` is what it does with those directions withheld -- which is why
    // this line was a lie before the withholding existed, and is a measurement
    // now.
    if named("scouting/multicast/enabled") {
        exp.record("scouting/multicast/enabled", KeyEffect::AlreadyTheBehaviour);
    }
    // R2788 — `plugins`, onto `--plugins <section>`: the WHOLE section as its
    // JSON5 text, which the storage host runs its storage manager from.
    //
    // ⚠ NOT dropped the way `low_pass_filter` and `access_control/*` are, and
    // the difference is what an argv can state. Those keys are documents the
    // demo's flags could only approximate (one global cap, one deny list), so
    // expanding them would start a node enforcing part of what the file says.
    // This flag takes the section verbatim, so nothing is approximated: the
    // storage host reads it with the same reader a config write goes through.
    //
    // Only `--storage-host` runs a storage manager. The run is that mode when it
    // was TYPED, or when the FILE selected it (a peer-mode document whose section
    // declares a storage, above); any other run is told the section was withheld
    // from it, by name, rather than handed a flag it would reject. A `mode:
    // "router"` document with storages lands here: the host announces a peer.
    if named("plugins") {
        let run_flag = typed_role
            .map(|(flag, _)| flag)
            .or(selected.map(|s| s.flag));
        // The storage host this run starts: the tokio engine's, or the cooperative engine's where
        // the run is `--coop-engine`. A build with the cooperative one alone runs no storage
        // manager on a `--storage-host` run of the tokio engine, which exits(2) naming its feature.
        let hosts = cfg!(feature = "adminspace-config-hotreload")
            || (cfg!(feature = "engine-coop") && exp.typed("--coop-engine"));
        let blocked = no_sink("plugins").or_else(|| {
            if run_flag != Some("--storage-host") {
                Some(KeyEffect::WithheldFromThisRun(
                    "a storage manager (only --storage-host runs one)",
                ))
            } else if !hosts {
                Some(KeyEffect::WithheldFromThisRun(
                    "a storage manager (this build runs one on --coop-engine --storage-host)",
                ))
            } else {
                None
            }
        });
        let section = cfg
            .plugins
            .as_ref()
            .map(|section| section.to_json5_text())
            .unwrap_or_default();
        exp.pair("plugins", "--plugins", section, blocked);
    }
    // The node that loads the plugins of a library is the cooperative storage host's, which takes
    // the keys of its document that say how on zenohd's own `--cfg <key>:<value>`. Any other run
    // is told the key was withheld from it, by name.
    let loader_withheld = {
        let run_flag = typed_role
            .map(|(flag, _)| flag)
            .or(selected.map(|s| s.flag));
        let loads = run_flag == Some("--storage-host")
            && cfg!(feature = "engine-coop")
            && exp.typed("--coop-engine");
        (!loads).then_some(KeyEffect::WithheldFromThisRun(
            "a plugin of a library (only the --coop-engine --storage-host node loads one)",
        ))
    };
    // `plugins_loading/search_dirs`, onto `--cfg plugins_loading/search_dirs:<list>`, taken
    // verbatim like `--plugins`.
    if named("plugins_loading/search_dirs") {
        let blocked = no_sink("plugins_loading/search_dirs").or(loader_withheld);
        let dirs = cfg
            .plugin_search_dirs
            .as_ref()
            .map(|dirs| dirs.to_json5_text())
            .unwrap_or_default();
        exp.cfg("plugins_loading/search_dirs", dirs, blocked);
    }
    // `aggregation/{subscribers,publishers}`, onto `--aggregation-subscribers
    // <list>` and `--aggregation-publishers <list>`. Every run that declares a
    // subscriber or a publisher of its own takes them: a single-session run's
    // session, a peer node's own declarations and a storage host's storages. A
    // router-hat declares none. An empty list is upstream's default.
    {
        let run_flag = typed_role
            .map(|(flag, _)| flag)
            .or(selected.map(|s| s.flag));
        for (key, flag, list) in [
            (
                "aggregation/subscribers",
                "--aggregation-subscribers",
                &cfg.aggregation_subscribers,
            ),
            (
                "aggregation/publishers",
                "--aggregation-publishers",
                &cfg.aggregation_publishers,
            ),
        ] {
            if !named(key) {
                continue;
            }
            if list.is_empty() {
                exp.record(key, KeyEffect::AlreadyTheBehaviour);
                continue;
            }
            let blocked = no_sink(key).or_else(|| {
                (run_flag == Some("--router-hat")).then_some(KeyEffect::WithheldFromThisRun(
                    "a declaration of its own (a --router-hat declares none)",
                ))
            });
            let text = wz::runtime_tokio::json5::Json5Value::Array(
                list.iter()
                    .map(|member| wz::runtime_tokio::json5::Json5Value::String(member.clone()))
                    .collect(),
            )
            .to_json5_text();
            exp.pair(key, flag, text, blocked);
        }
    }
    // `stats/filters`, onto `--stats-filters <list>` of the filters' keys. Every
    // run counts its sessions' payloads, so every run takes it; an empty list is
    // upstream's default.
    if named("stats/filters") {
        if cfg.stats_filters.is_empty() {
            exp.record("stats/filters", KeyEffect::AlreadyTheBehaviour);
        } else {
            let text = wz::runtime_tokio::json5::Json5Value::Array(
                cfg.stats_filters
                    .iter()
                    .map(|key| wz::runtime_tokio::json5::Json5Value::String(key.clone()))
                    .collect(),
            )
            .to_json5_text();
            exp.pair(
                "stats/filters",
                "--stats-filters",
                text,
                no_sink("stats/filters"),
            );
        }
    }
    // `plugins_loading/enabled`, onto `--cfg plugins_loading/enabled:<bool>` under the same
    // precondition. The value is the configuration's, which the daemon reading turns on whatever
    // the file says, so the node gains the pair whether or not the file names the key, and a
    // named `false` is reported overridden.
    {
        const KEY: &str = "plugins_loading/enabled";
        let blocked = no_sink(KEY).or(loader_withheld);
        let on = cfg.plugins_loading_enabled == Some(true);
        if !named(KEY) {
            if on && blocked.is_none() {
                exp.decide_cfg(KEY, String::from("true"));
            }
        } else if blocked.is_none() && daemon_overrode(KEY) {
            exp.decide_cfg(KEY, on.to_string());
            exp.record(KEY, KeyEffect::OverriddenByTheDaemonForm);
        } else {
            exp.cfg(KEY, on.to_string(), blocked);
        }
    }
    // The run-mode the expanded argv runs, typed or selected by the file, and
    // how that run-mode hosts the admin space the configuration enables.
    let run_flag = typed_role
        .map(|(flag, _)| flag)
        .or(selected.as_ref().map(|s| s.flag));
    let admin_host = admin_host_of(
        cfg.adminspace.is_some(),
        run_flag,
        cfg!(feature = "engine-coop") && exp.typed("--coop-engine"),
    );
    // §5.23 `adminspace-core` — `metadata`, onto `--metadata <value>`: the whole
    // value as JSON5 text, taken VERBATIM like `--plugins`, so nothing is
    // approximated. Every run-mode that hosts an adminspace takes it; the value
    // is served as `local_data`'s `metadata`.
    if named("metadata") {
        // The per-build sink list says whether ANY run-mode of this binary can
        // serve the value; this says whether THIS run does. A run that hosts no
        // admin space is told the value was withheld rather than reported
        // applied to a node with nowhere to serve it.
        let blocked = no_sink("metadata").or(match admin_host {
            DaemonAdminHost::Nowhere(missing) => Some(KeyEffect::WithheldFromThisRun(missing)),
            DaemonAdminHost::Always | DaemonAdminHost::OnTheFlag => None,
        });
        let value = cfg
            .metadata
            .as_ref()
            .map(|value| value.to_json5_text())
            .unwrap_or_default();
        exp.pair("metadata", "--metadata", value, blocked);
    }
    // The admin space the configuration enables, which the daemon reading does
    // whatever the document says about `adminspace/enabled`, under the
    // permissions the file states. A run-mode that hosts it on
    // `--config-queryable` gains that flag whether or not the file has an
    // `adminspace` block; the router and storage hosts serve theirs with no
    // flag.
    //
    // zenoh states the admin space as ONE `permissions.write`; wz splits it
    // into hosting the write subscriber (`--config-writable`) and permitting
    // the write (`--config-write-permit`), so the single upstream key expands
    // to both — either alone yields a node that does not do what the operator's
    // file says, which is why the key's verdict below is the WEAKER of the two.
    let admin_keys = [
        "adminspace/enabled",
        "adminspace/permissions/read",
        "adminspace/permissions/write",
    ];
    match admin_host {
        DaemonAdminHost::Nowhere(missing) => {
            for key in admin_keys {
                if named(key) {
                    exp.record(key, KeyEffect::WithheldFromThisRun(missing));
                }
            }
        }
        DaemonAdminHost::Always | DaemonAdminHost::OnTheFlag => {
            if admin_host == DaemonAdminHost::OnTheFlag && !exp.typed("--config-queryable") {
                exp.added.push(String::from("--config-queryable"));
            }
            if named("adminspace/enabled") {
                let effect = if daemon_overrode("adminspace/enabled") {
                    KeyEffect::OverriddenByTheDaemonForm
                } else {
                    KeyEffect::AlreadyTheBehaviour
                };
                exp.record("adminspace/enabled", effect);
            }
            let permissions = ingest.adminspace_permissions;
            if named("adminspace/permissions/read") {
                exp.presence(
                    "adminspace/permissions/read",
                    "--no-admin-read",
                    !permissions.read,
                    None,
                );
            }
            if named("adminspace/permissions/write") {
                let hosted = exp.decide_presence("--config-writable", permissions.write, None);
                let permitted =
                    exp.decide_presence("--config-write-permit", permissions.write, None);
                let effect = if hosted == permitted {
                    hosted
                } else if hosted.reached_the_node() && permitted.reached_the_node() {
                    KeyEffect::Expanded
                } else if hosted.reached_the_node() {
                    permitted
                } else {
                    hosted
                };
                exp.record("adminspace/permissions/write", effect);
            }
        }
    }

    let Expansion { added, effects, .. } = exp;
    let mut argv: Vec<String> = rest.to_vec();
    argv.extend(added.iter().cloned());
    Ok(Some(StockConfigExpansion {
        path,
        argv,
        added,
        effects,
        named: ingest.named,
        ignored: ingest.ignored,
        stated_for_other_modes: ingest.stated_for_other_modes,
        mode: ingest.config.mode,
        mode_unstated,
        // The reader is shared with the zenoh-c ABI, which rebases what it resolved on zenoh-c's
        // values; this node rebases it on zenoh's, as `resolve_policy` opens one with no file.
        policies: ingest
            .config
            .policies
            .over_original(wz::runtime_tokio::policy::Original::Zenoh),
    }))
}

/// What [`expand_stock_zenoh_config`] made of an operator's config file.
///
/// `ignored` is carried out rather than logged inside so the caller decides
/// where it goes — and so a test can assert on it as a value.
#[cfg(feature = "zenoh-config")]
#[derive(Debug)]
pub(crate) struct StockConfigExpansion {
    /// The file that was read.
    pub(crate) path: String,
    /// The command line the rest of `main` should parse.
    pub(crate) argv: Vec<String>,
    /// Only what the file contributed, in the order it was appended.
    pub(crate) added: Vec<String>,
    /// R2091 (open-debt item 508) — what became of each honoured key the file
    /// named, decided at the site that decides the flag.
    pub(crate) effects: Vec<(&'static str, KeyEffect)>,
    /// The honoured keys the file actually named.
    pub(crate) named: Vec<&'static str>,
    /// The keys the file carried that wz does not honour.
    pub(crate) ignored: Vec<String>,
    /// R2081 (open-debt item 500) — honoured keys the file states only for OTHER
    /// modes. Carried out rather than dropped for the same reason `ignored` is:
    /// the operator's file said something, and it did not say it to this node.
    pub(crate) stated_for_other_modes: Vec<&'static str>,
    /// The role this node ends up in, so the report above can name WHO the
    /// other-modes rows were not for.
    pub(crate) mode: WhatAmI,
    /// R2109 (open-debt item 514) — set when the file named no `mode` at all.
    ///
    /// The other four partitions all enumerate keys the file WROTE, so none of
    /// them can carry a key it did not: a mode-less document produced a report
    /// in which the word `mode` never appeared, and the run-mode it selected was
    /// visible only as a flag on the `argv +=` line an operator would have to
    /// know to read. Carried out as a value rather than printed inside the
    /// expansion for the reason `ignored` is: a test can assert on a value.
    pub(crate) mode_unstated: Option<wz::runtime_tokio::zenoh_config::UnstatedMode>,
    /// The node's policies as the file's `zext` member resolved them over the build defaults, and
    /// where each value came from: the node's snapshot, which `main` hands its tuning
    /// ([`TransportTuning::from_argv_under`]) and through it every session, router and socket of
    /// the node. Every value from the build defaults when the file has no
    /// such member; a member the reader refused is the expansion's error, never this.
    pub(crate) policies: wz::runtime_tokio::policy_document::Resolved,
}

#[cfg(feature = "zenoh-config")]
impl StockConfigExpansion {
    /// R2124 (open-debt item 504) — EVERY AXIS THIS EXPANSION CARRIES, AS
    /// LABELLED LINES, so the demo prints the report instead of composing it.
    ///
    /// # The gap this closes
    ///
    /// The reader's partition grew three times — `stated_for_other_modes`
    /// (item 500), the per-key verdicts (item 508), `mode_unstated` (item 514)
    /// — and each time an operator saw the new axis only because somebody
    /// remembered to add an `eprintln!` in `main`. Nothing bound the two.
    /// MEASURED before this existed: deleting the READ line reded nothing
    /// across 41 tests, and the only thing that ever caught a deletion was
    /// `dead_code`, which fires just when the deleted line was a field's LAST
    /// reader.
    ///
    /// # Why a list and not a `Display`
    ///
    /// The label is the half a test can hold. `every_axis_the_reader_hands_over
    /// _reaches_a_line` destructures this struct — so a new field does not
    /// compile until it is judged — and then checks that each REPORTING field's
    /// value actually reaches the rendered text. A single formatted blob would
    /// pass the second check by accident the moment any field's value appeared
    /// anywhere in it.
    ///
    /// The rendering is byte-for-byte what the six hand-written lines produced,
    /// because operators and the deploy leg both read these strings.
    pub(crate) fn report_lines(&self) -> Vec<(&'static str, String)> {
        let mut out: Vec<(&'static str, String)> = Vec::new();
        out.push(("READ", format!("{:?}", self.named)));
        out.push(("APPLIED", format!("{:?}", self.applied())));
        let read_only = self.read_but_not_applied_with_reasons();
        if !read_only.is_empty() {
            out.push(("READ BUT NOT APPLIED", format!("{read_only:?}")));
        }
        // R2109 (open-debt item 514) — the answer the three above cannot carry,
        // because all three enumerate keys the FILE WROTE. A document naming no
        // `mode` produced a report in which the word never appeared, while the
        // run-mode it silently selected sat on the `argv +=` line as a bare
        // flag — read one way by the zenoh library and the other by zenohd.
        if let Some(unstated) = &self.mode_unstated {
            out.push(("MODE UNSTATED", format!("- {unstated}")));
        }
        // R2081 (open-debt item 500) — a key the file states as a
        // `{ router, peer, client }` table naming no row for this node's mode
        // is neither honoured nor ignored: the operator's file spoke, and it
        // did not speak to this node.
        if !self.stated_for_other_modes.is_empty() {
            out.push((
                "STATED FOR OTHER MODES",
                format!(
                    "{:?} (this node is {})",
                    self.stated_for_other_modes,
                    self.mode.to_str()
                ),
            ));
        }
        // The policies the file's `zext` member chose, each with the layer it came from; none is
        // printed when every value is the build's own.
        let chosen = self.chosen_policies();
        if !chosen.is_empty() {
            out.push(("POLICIES", format!("{chosen:?}")));
        }
        // Said out loud rather than swallowed: a reader that applies what it
        // knows in silence lets a TLS root-CA path look like it took effect.
        for key in &self.ignored {
            out.push(("IGNORED", key.clone()));
        }
        out.push(("argv +=", format!("{:?}", self.added)));
        out
    }

    /// Each policy the file's `zext` member chose, as `<policy> = <value> (<layer>)`, in the order
    /// of the build's policies; a policy left at the build default is not one of them.
    pub(crate) fn chosen_policies(&self) -> Vec<String> {
        use wz::runtime_tokio::policy_document::Origin;

        self.policies
            .provenance
            .iter()
            .filter(|(_, origin)| *origin != Origin::BuildDefault)
            .map(|(entry, origin)| {
                format!(
                    "{} = {} ({origin})",
                    entry.id(),
                    entry.value_in(&self.policies.policy)
                )
            })
            .collect()
    }

    /// The honoured keys that reach a flag in THIS build.
    ///
    /// R2081 (open-debt item 208) — the split lives HERE and not at the print
    /// site, because a test cannot reach `main` and a second copy of the filter
    /// would be a second answer to "did my setting take effect". One derivation,
    /// read by the report and by the witnesses.
    /// R2091 (open-debt item 508) — derived from what the expansion DID, not
    /// from a per-build list of keys it could never do. The two differ every
    /// time a flag's precondition is unmet by the invocation: measured before
    /// this round, a `mode: "peer"` drop-in naming
    /// `scouting/multicast/{listen,address}`, `queries_default_timeout`,
    /// `transport/link/tls/root_ca_certificate` and `adminspace/enabled` printed
    /// all five as APPLIED with `argv += ["--listen", …]` and nothing else.
    pub(crate) fn applied(&self) -> Vec<&'static str> {
        self.named
            .iter()
            .copied()
            .filter(|k| self.effect(k).is_some_and(KeyEffect::reached_the_node))
            .collect()
    }

    /// The honoured keys that did NOT reach this node.
    ///
    /// A key with no recorded verdict lands HERE and not in [`Self::applied`],
    /// which is the safe side of the only bug this split can have: the report
    /// can never call a key applied unless a decision site said so.
    pub(crate) fn read_but_not_applied(&self) -> Vec<&'static str> {
        self.named
            .iter()
            .copied()
            .filter(|k| !self.effect(k).is_some_and(KeyEffect::reached_the_node))
            .collect()
    }

    /// [`Self::read_but_not_applied`], each key carrying WHY.
    ///
    /// Without the reason "not applied" sends an operator looking in their file
    /// for a defect that is in the invocation — a withheld `--scout-addr` is not
    /// a mistyped group, it is a run that answers no scouts.
    pub(crate) fn read_but_not_applied_with_reasons(&self) -> Vec<String> {
        self.read_but_not_applied()
            .into_iter()
            .map(|k| {
                let why = self
                    .effect(k)
                    .map_or_else(|| UNRECORDED_VERDICT.to_string(), KeyEffect::why_not);
                format!("{k} ({why})")
            })
            .collect()
    }

    fn effect(&self, key: &str) -> Option<KeyEffect> {
        self.effects
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| *e)
    }
}

/// What [`StockConfigExpansion::read_but_not_applied_with_reasons`] prints for a
/// key no decision site spoke for.
///
/// Named rather than inlined so the gate that forbids it
/// (`every_named_key_gets_a_verdict_from_the_site_that_decides_its_flag`) checks
/// for the same string the report would print.
#[cfg(feature = "zenoh-config")]
pub(crate) const UNRECORDED_VERDICT: &str = "no decision site spoke for it";

/// R2091 (open-debt item 508) — what became of ONE honoured key the file named.
///
/// The report used to derive this from a per-BUILD list of keys with no sink,
/// which answers a question nobody asked: "could this binary EVER act on the
/// key". What an operator asks is whether THIS RUN did, and the two differ
/// wherever a flag carries a precondition the invocation does not meet. Six of
/// the honoured keys have such a precondition, and before this round every one
/// of them was reported APPLIED while the expansion silently withheld its flag.
#[cfg(feature = "zenoh-config")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyEffect {
    /// The file's value reached the command line, as the flag that carries it.
    Expanded,
    /// No flag from this key, and none was needed: what the file states is
    /// what this node does without it.
    AlreadyTheBehaviour,
    /// The operator typed the same value; the file is redundant, not ignored.
    AlreadyOnTheCommandLine,
    /// The operator typed a DIFFERENT value, and an explicit argv beats a file.
    OverriddenOnTheCommandLine,
    /// This BUILD compiled no sink for the key.
    NoSinkInThisBuild,
    /// This RUN has nothing the flag could qualify, so the expansion withheld
    /// it rather than hand the binary an argument it exits(2) on. The `&str`
    /// names what is missing.
    WithheldFromThisRun(&'static str),
    /// `mode` only: the run-mode these endpoints select announces a different
    /// role than the file asked for.
    NotTheRoleTheseEndpointsSelect,
    /// The file states a value zenohd writes over after it loads the file
    /// (`DAEMON_OVERRIDES` in the runtime's `zenoh_config`), and a `--config`
    /// run reads the file as zenohd does: `adminspace/enabled: false` and
    /// `plugins_loading/enabled: false`.
    OverriddenByTheDaemonForm,
    /// R2099 (open-debt item 512) — the key is a LIST and only SOME of its
    /// members reached the command line.
    ///
    /// [`Self::reached_the_node`] is FALSE for it, which is the whole point:
    /// item 512 was a `listen/endpoints` naming two addresses, a node bound to
    /// one of them, and the key reported APPLIED. "Applied to most of it" is not
    /// a state an operator can act on -- they read APPLIED and believe both
    /// addresses answer.
    ///
    /// Population ZERO for every expansion this binary produces, and that is a
    /// claim rather than an accident: both list-valued keys now carry every
    /// member (see [`list_key_effect`]'s callers). It is a live guard against a
    /// FUTURE run-mode that carries fewer, which is exactly the shape item 512
    /// took -- so its own witness drives [`list_key_effect`] directly rather
    /// than waiting for such a run-mode to exist.
    PartlyExpanded { named: usize, carried: usize },
}

/// R2099 (open-debt item 512) — the run-mode the FILE selected, and how much of
/// each endpoint LIST the emitted argv actually carries.
///
/// Was a `(&'static str, WhatAmI)` pair. It grew the two counts because the
/// `listen/endpoints` and `connect/endpoints` verdicts must be DERIVED from what
/// the selection emitted rather than asserted beside it: item 512 is a site that
/// wrote `listen.first()` and `KeyEffect::Expanded` three hundred lines apart,
/// with nothing in between comparing them. Now the same block that pushes the
/// flag records how many members went with it, and [`list_key_effect`] does the
/// comparison.
#[cfg(feature = "zenoh-config")]
#[derive(Clone, Copy)]
struct Selected {
    /// The run-mode flag this expansion emitted (`--peer` / `--router-hat` /
    /// `--connect`).
    flag: &'static str,
    /// The wire role that run-mode announces, compared against `mode`.
    role: WhatAmI,
    /// How many `listen/endpoints` members the emitted flag carries.
    listen_carried: usize,
    /// How many `connect/endpoints` members the emitted argv carries.
    connect_carried: usize,
}

/// Whether a `plugins` section declares at least one storage for the storage
/// manager: `plugins.storage_manager.storages` is an object with a member.
///
/// The question the file's role selection asks, because the storage host is the
/// only run-mode that hosts a storage. It reads the SECTION as parsed and not as
/// text, and it counts a declaration, not a well-formed one: whether a storage
/// is valid is the host's reader's judgement at startup, and a document with a
/// broken storage should reach that reader and be told so rather than come up
/// as a peer that hosts nothing.
#[cfg(feature = "zenoh-config")]
fn declares_a_storage(plugins: Option<&wz::runtime_tokio::json5::Json5Value>) -> bool {
    use wz::runtime_tokio::json5::Json5Value;
    let Some(Json5Value::Object(plugins)) = plugins else {
        return false;
    };
    let Some((_, Json5Value::Object(manager))) =
        plugins.iter().find(|(n, _)| n == "storage_manager")
    else {
        return false;
    };
    matches!(
        manager.iter().find(|(n, _)| n == "storages"),
        Some((_, Json5Value::Object(storages))) if !storages.is_empty()
    )
}

/// The verdict for a key that reaches one flag per link that reads it, from
/// what became of each flag this run opened a link for; `none` when the run
/// opens no such link.
///
/// A flag the operator typed with another value outranks the others: the file's
/// value then reaches some of the node's links and not all, and a key reported
/// applied would tell the operator every link carries it. That is the reason a
/// list carried in part is not applied ([`list_key_effect`]).
#[cfg(feature = "zenoh-config")]
fn combined_link_effect(outcomes: &[KeyEffect], none: KeyEffect) -> KeyEffect {
    [
        KeyEffect::OverriddenOnTheCommandLine,
        KeyEffect::Expanded,
        KeyEffect::AlreadyOnTheCommandLine,
    ]
    .into_iter()
    .find(|effect| outcomes.contains(effect))
    .unwrap_or(none)
}

/// R2099 (open-debt item 512) — the verdict for a LIST-valued key, derived from
/// how many members the document named against how many the expansion actually
/// put on the command line.
///
/// A FUNCTION of the two counts, not a judgement made at the decision site,
/// because item 512 is precisely what happens when the site asserts the verdict
/// instead of deriving it: the site that wrote `listen.first()` also wrote
/// `Expanded`, and nothing compared them. Both callers pass the count they
/// actually emitted, so a truncation cannot be reported as an application.
#[cfg(feature = "zenoh-config")]
fn list_key_effect(named: usize, carried: usize) -> KeyEffect {
    if carried == named {
        KeyEffect::Expanded
    } else {
        KeyEffect::PartlyExpanded { named, carried }
    }
}

#[cfg(feature = "zenoh-config")]
impl KeyEffect {
    /// Whether this node's behaviour carries what the file's key says.
    pub(crate) fn reached_the_node(self) -> bool {
        matches!(
            self,
            Self::Expanded | Self::AlreadyTheBehaviour | Self::AlreadyOnTheCommandLine
        )
    }

    /// The reason the report prints. Empty for the applied half, which never
    /// asks for one.
    ///
    /// R2099 — `String` rather than `&'static str` because
    /// [`Self::PartlyExpanded`] answers with NUMBERS, and an operator told "some
    /// of your endpoints reached the node" without being told how many has been
    /// given a puzzle instead of a fact.
    pub(crate) fn why_not(self) -> String {
        match self {
            Self::Expanded | Self::AlreadyTheBehaviour | Self::AlreadyOnTheCommandLine => {
                String::new()
            }
            Self::OverriddenOnTheCommandLine => "the command line says otherwise".into(),
            Self::NoSinkInThisBuild => "no sink in this build".into(),
            Self::WithheldFromThisRun(what) => what.into(),
            Self::NotTheRoleTheseEndpointsSelect => {
                "these endpoints select a run-mode in another role".into()
            }
            Self::OverriddenByTheDaemonForm => {
                "a --config run reads the file as zenohd does, which writes its own value here"
                    .into()
            }
            Self::PartlyExpanded { named, carried } => {
                format!("only {carried} of its {named} endpoints reach this run-mode")
            }
        }
    }
}

/// The expansion under construction: the flags it has added, and the verdict it
/// has recorded for each key it has passed.
///
/// R2091 (open-debt item 508) — the two travel together, and every site goes
/// through [`Expansion::pair`] / [`Expansion::presence`], because a site that
/// could report one thing and add another is exactly the defect item 508 names.
/// Before this round the report was derived a second time, from a different
/// input, at a different place.
#[cfg(feature = "zenoh-config")]
struct Expansion<'a> {
    rest: &'a [String],
    added: Vec<String>,
    effects: Vec<(&'static str, KeyEffect)>,
}

#[cfg(feature = "zenoh-config")]
impl Expansion<'_> {
    fn typed(&self, flag: &str) -> bool {
        self.rest.iter().any(|a| a == flag)
    }

    fn record(&mut self, key: &'static str, effect: KeyEffect) {
        self.effects.push((key, effect));
    }

    /// Decide a `<flag> <value>` key's fate AND act on the decision.
    fn decide_pair(
        &mut self,
        flag: &'static str,
        value: String,
        blocked: Option<KeyEffect>,
    ) -> KeyEffect {
        if let Some(blocked) = blocked {
            return blocked;
        }
        // Keyed on the flag's PRESENCE and not on `parse_pair`, so a trailing
        // `--max-links` with no value still counts as typed: the old code
        // withheld on presence, and reading it as absent would append a second
        // copy of a flag the operator already gave.
        if self.typed(flag) {
            return match parse_pair(self.rest, flag) {
                Some(typed) if typed == value => KeyEffect::AlreadyOnTheCommandLine,
                _ => KeyEffect::OverriddenOnTheCommandLine,
            };
        }
        self.added.push(String::from(flag));
        self.added.push(value);
        KeyEffect::Expanded
    }

    fn pair(
        &mut self,
        key: &'static str,
        flag: &'static str,
        value: String,
        blocked: Option<KeyEffect>,
    ) -> KeyEffect {
        let effect = self.decide_pair(flag, value, blocked);
        self.record(key, effect);
        effect
    }

    /// R2593 — one key of a kind's link configuration, onto
    /// `--link-config <kind>#<span_key>=<value>`.
    ///
    /// `--link-config` is repeatable and layered, so "already typed" is a
    /// question about the KEY, not the flag: an operator's `--link-config
    /// tcp#so_sndbuf=…` says nothing about the file's `so_rcvbuf`. The typed
    /// occurrences for `kind` are read the way the binary reads them, and only a
    /// typed value for this same key decides the key. The expanded flag lands
    /// after the typed argv, where a later span would win, which is exactly why
    /// a key the operator typed is never expanded over.
    fn link_config(&mut self, key: &'static str, kind: &str, span_key: &str, value: String) {
        self.link_config_kinds(key, &[kind], span_key, value);
    }

    /// `link_config` for a key upstream renders under SEVERAL kinds at
    /// once (`transport/link/tls/close_link_on_expiration` is the tls, quic and
    /// quic-datagram inspectors' alike): each kind is decided as that function
    /// decides one, and the key's one verdict is `Expanded` when any kind took
    /// the file's value, else `OverriddenOnTheCommandLine` when any kind's typed
    /// value differs, else `AlreadyOnTheCommandLine`.
    fn link_config_kinds(
        &mut self,
        key: &'static str,
        kinds: &[&str],
        span_key: &str,
        value: String,
    ) {
        use wz::runtime_tokio::locator::{config_span_keys, config_span_value};
        let typed_spans = parse_pairs(self.rest, "--link-config");
        let (mut expanded, mut overridden) = (false, false);
        for kind in kinds {
            let typed: Option<Option<String>> = typed_spans
                .iter()
                .filter_map(|v| v.split_once('#'))
                .filter(|(k, span)| k == kind && config_span_keys(span).any(|s| s == span_key))
                .map(|(_, span)| config_span_value(span, span_key).map(str::to_string))
                // The LAST typed span for the key is the one the binary keeps.
                .next_back();
            match typed {
                Some(Some(typed)) if typed == value => {}
                Some(_) => overridden = true,
                None => {
                    self.added.push(String::from("--link-config"));
                    self.added.push(format!("{kind}#{span_key}={value}"));
                    expanded = true;
                }
            }
        }
        let effect = if expanded {
            KeyEffect::Expanded
        } else if overridden {
            KeyEffect::OverriddenOnTheCommandLine
        } else {
            KeyEffect::AlreadyOnTheCommandLine
        };
        self.record(key, effect);
    }

    /// A presence flag: the file's `true` is what asks for it, and its `false`
    /// is what the absent flag already means.
    fn decide_presence(
        &mut self,
        flag: &'static str,
        on: bool,
        blocked: Option<KeyEffect>,
    ) -> KeyEffect {
        match (blocked, self.typed(flag), on) {
            // The operator typed the flag and the file asks for it too: the node
            // does what both say, so the key is not "withheld". A run-level block
            // is only a reason the EXPANSION would not add the flag, and the flag
            // is already there. A build with no sink stays reported as such.
            (Some(KeyEffect::WithheldFromThisRun(_)), true, true) => {
                KeyEffect::AlreadyOnTheCommandLine
            }
            (Some(blocked), _, _) => blocked,
            (None, true, true) => KeyEffect::AlreadyOnTheCommandLine,
            (None, true, false) => KeyEffect::OverriddenOnTheCommandLine,
            (None, false, true) => {
                self.added.push(String::from(flag));
                KeyEffect::Expanded
            }
            (None, false, false) => KeyEffect::AlreadyTheBehaviour,
        }
    }

    /// R2633 — the configured router link weights, onto a repeatable
    /// `--router-link-weight <zid>=<weight>`.
    ///
    /// Built on [`Self::link_config`]'s rule and not on [`Self::pair`]'s: the
    /// flag is repeatable, so "already typed" is a question about the
    /// DESTINATION rather than about the flag. An operator's weight toward one
    /// neighbour says nothing about the file's weight toward another, and a row
    /// whose destination the operator already typed must not be expanded over.
    ///
    /// The key's single verdict comes from [`list_key_effect`], the same
    /// derivation the endpoint lists use: all rows carried is `Expanded`, some
    /// carried is `PartlyExpanded { named, carried }` — a count, because an
    /// operator told "some of your weights reached the node" without being told
    /// how many has been handed a puzzle instead of a fact.
    #[cfg(feature = "router-hat-router")]
    fn router_link_weights(
        &mut self,
        key: &'static str,
        rows: &[wz::runtime_tokio::routing_policy::TransportWeight],
        blocked: Option<KeyEffect>,
    ) -> KeyEffect {
        if let Some(blocked) = blocked {
            self.record(key, blocked);
            return blocked;
        }
        let typed: Vec<String> = parse_pairs(self.rest, "--router-link-weight")
            .iter()
            .filter_map(|v| v.split_once('=').map(|(z, _)| String::from(z)))
            .collect();
        let mut carried = 0usize;
        for row in rows {
            let hex = wz::runtime_tokio::zid_hex::zid_to_zenoh_hex(row.dst_zid.as_slice());
            if typed.contains(&hex) {
                continue;
            }
            self.added.push(String::from("--router-link-weight"));
            self.added.push(format!("{hex}={}", row.weight.get()));
            carried += 1;
        }
        let effect = list_key_effect(rows.len(), carried);
        self.record(key, effect);
        effect
    }

    fn presence(
        &mut self,
        key: &'static str,
        flag: &'static str,
        on: bool,
        blocked: Option<KeyEffect>,
    ) -> KeyEffect {
        let effect = self.decide_presence(flag, on, blocked);
        self.record(key, effect);
        effect
    }

    /// Decide a key that goes onto zenohd's `--cfg <key>:<value>` AND act on the decision.
    ///
    /// `--cfg` is repeatable, so "already typed" is a question about the KEY, as for
    /// [`Self::link_config`]: the LAST typed pair for the key is the one the node keeps, and its
    /// value is compared as the JSON5 value it is, not as text.
    fn decide_cfg(&mut self, key: &'static str, value: String) -> KeyEffect {
        use wz::runtime_tokio::json5::parse;
        let typed = parse_pairs(self.rest, "--cfg")
            .into_iter()
            .filter_map(|pair| {
                let (typed_key, typed_value) = pair.split_once(':')?;
                (typed_key.strip_prefix('/').unwrap_or(typed_key) == key)
                    .then(|| typed_value.to_owned())
            })
            .next_back();
        match typed {
            Some(typed) if parse(&typed).ok() == parse(&value).ok() => {
                KeyEffect::AlreadyOnTheCommandLine
            }
            Some(_) => KeyEffect::OverriddenOnTheCommandLine,
            None => {
                self.added.push(String::from("--cfg"));
                self.added.push(format!("{key}:{value}"));
                KeyEffect::Expanded
            }
        }
    }

    fn cfg(&mut self, key: &'static str, value: String, blocked: Option<KeyEffect>) -> KeyEffect {
        let effect = match blocked {
            Some(blocked) => blocked,
            None => self.decide_cfg(key, value),
        };
        self.record(key, effect);
        effect
    }
}

/// R2072 (open-debt item 496) — `--check-topology <file>`, once per node:
/// answer the SET question about a whole deployment before any of it starts.
///
/// ## Why a surface of its own, and not a widening of `--config`
///
/// [`expand_stock_zenoh_config`] reads the ONE file this process is about to
/// become, and `validate_topology` cannot be reached from there. That node's
/// `connect` list points OUTSIDE a set of one, so every entry in it would come
/// back as a dangling target and the operator would be told their working
/// deployment is broken — the exact false positive R2070b built its controls
/// against. The set question needs the set, and only a caller holding every
/// node's file can supply it. This is that caller: R2070b shipped the verdict
/// with no consumer, and a verdict nothing asks for is a verdict nobody gets.
///
/// ## What the files are read as
///
/// A CLOSED deployment. "No node listens on it" means no node AMONG THESE, so
/// handing this a fragment is answerable and the answer is its outward dials —
/// the contract `validate_topology` states, surfaced here rather than
/// softened. Nothing is started, resolved or probed: the verdict is a property
/// of the documents, so it reproduces on a machine with no network.
///
/// Per-node defects are collected FIRST and named with the file that carried
/// them, because a set verdict over a config that cannot work on its own would
/// answer the harder question while the easier one is still open.
#[cfg(feature = "zenoh-config")]
pub(crate) fn check_topology(
    rest: &[String],
    read_file: impl FnMut(&str) -> Result<String, String>,
) -> Option<Result<String, String>> {
    check_topology_for_build(
        rest,
        read_file,
        wz::runtime_tokio::compiled_in_link_schemes(),
    )
}

/// [`check_topology`] with the reader's link census named rather than taken
/// from this binary.
///
/// R2070's rule, applied here: a verdict that depends on WHO READS IT takes the
/// reader as an argument. "Can this deployment form a network" is a property of
/// the documents; "can THIS build open that endpoint" is a property of cargo's
/// feature selection, and a test asking the first must not be answered with the
/// second.
#[cfg(feature = "zenoh-config")]
pub(crate) fn check_topology_for_build(
    rest: &[String],
    mut read_file: impl FnMut(&str) -> Result<String, String>,
    compiled_in_schemes: &[&str],
) -> Option<Result<String, String>> {
    use wz::runtime_tokio::zenoh_config::{
        validate_topology_with_external, ConfigReading, ZenohNodeConfig,
    };

    let paths = parse_repeated(rest, "--check-topology");
    // R2117 (open-debt item 498) — the listeners this deployment does NOT
    // manage, named by the operator.
    let external = parse_repeated(rest, "--check-topology-external");
    if paths.is_empty() {
        // A flag that silently does nothing is the refusal this file already
        // makes for `--payload-format` without `--fields`: an operator who
        // typed the widening and no set to widen has asked a question with no
        // subject, and answering `None` here would exit as if they had asked
        // for the demo instead.
        if !external.is_empty() {
            return Some(Err(String::from(
                "--check-topology-external names a listener outside the set and \
                 there is no set: give --check-topology <file> too",
            )));
        }
        return None;
    }

    // A file that cannot be read or parsed ABORTS the check rather than being
    // dropped from the set. Judging N-1 nodes and reporting on them would
    // manufacture the very set defects this surface exists to state truly: the
    // absent node is often the router, and without it the remainder is "every
    // node is a client" plus a dangling dial apiece.
    let mut configs = Vec::with_capacity(paths.len());
    let mut notes = String::new();
    for path in &paths {
        let source = match read_file(path) {
            Ok(source) => source,
            Err(message) => return Some(Err(message)),
        };
        // Read as `--config` reads it, because the nodes this set describes
        // are the ones `--config` starts: a mode-less file is a router there,
        // and a verdict reached over a peer would be about another network.
        let ingest = match ZenohNodeConfig::from_json5_read_as(&source, ConfigReading::Daemon) {
            Ok(ingest) => ingest,
            Err(e) => return Some(Err(format!("--check-topology: {path}: {e}"))),
        };
        // Said out loud for the reason `--config` says it: a verdict of "these
        // can form a network" over a document half of whose keys were never
        // read would be taken for "this file is understood".
        for key in &ingest.ignored {
            notes.push_str(&format!("--check-topology: {path}: IGNORED {key}\n"));
        }
        // R2109 (open-debt item 514) — the SAME seam one surface over, and it
        // bites harder here than under `--config`: this check's whole verdict
        // is a function of the roles, and `validate_topology` is what says
        // "every node is a client, so nothing routes". A mode-less file is a
        // router here and a peer to a zenoh library session, and the reader
        // has to be told which reading it just got a verdict under.
        if let Some(unstated) = ingest.mode_left_unstated() {
            notes.push_str(&format!(
                "--check-topology: {path}: MODE UNSTATED - {unstated}\n"
            ));
        }
        configs.push(ingest.config);
    }

    let mut defects = String::new();
    let mut count = 0usize;
    for (path, config) in paths.iter().zip(configs.iter()) {
        for defect in config.validate_for_build(Some(compiled_in_schemes)) {
            count += 1;
            defects.push_str(&format!("  {path}: {defect}\n"));
        }
    }
    let verdict = validate_topology_with_external(&configs, &external);
    for defect in &verdict.defects {
        count += 1;
        defects.push_str(&format!("  {defect}\n"));
    }

    // R2117 (open-debt item 498) — the ASSUMPTIONS the verdict rests on, said
    // whichever way it goes. A fragment that checks out does so because the
    // operator named an outside listener, and a report that swallowed that
    // would read exactly like a closed deployment answering for itself. Said
    // on the failure path too: a set with one real dangling dial and three
    // externally answered ones is a different thing to go and look at.
    for answered in &verdict.externally_answered {
        notes.push_str(&format!(
            "--check-topology: EXTERNAL {} -> {:?} answered by a declared \
             outside listener, not by a node in this set\n",
            answered.node, answered.endpoint
        ));
    }

    if count == 0 {
        Some(Ok(format!(
            "{notes}--check-topology: {} node(s) can form the network they describe",
            configs.len()
        )))
    } else {
        Some(Err(format!(
            "{notes}--check-topology: this deployment cannot work:\n{}",
            defects.trim_end_matches('\n')
        )))
    }
}

/// R2141 (open-debt item 223) — `scouting/multicast/autoconnect`'s value in the
/// flag's own spelling: a comma-separated role list, or `none` for the empty set.
///
/// `none` and not an empty string: `autoconnect: []` is a REAL instruction
/// upstream (it is what a stock router's config resolves to), and an empty argv
/// value is not something the operator can type unambiguously — nor something
/// `parse_pair` could hand back distinguishably from an absent flag.
///
/// The names come from `WhatAmI::to_str`, which is what the parser matches
/// against, so the two directions cannot disagree about a spelling.
#[cfg(feature = "zenoh-config")]
fn render_autoconnect_roles(matcher: wz::runtime_tokio::zenoh_config::WhatAmIMatcher) -> String {
    use wz::runtime_tokio::zenoh_config::WhatAmI;
    let names: Vec<&str> = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
        .into_iter()
        .filter(|w| matcher.matches(*w))
        .map(|w| w.to_str())
        .collect();
    if names.is_empty() {
        String::from("none")
    } else {
        names.join(",")
    }
}

/// Keys the reader ingests that reach NO behaviour in this binary.
///
/// Empty is the goal and not the invariant — a key with no sink is a legitimate
/// state, but it has to be written down here rather than hide behind a report
/// that calls it honoured.
///
/// R311y844 made this BUILD-DEPENDENT, and the two kinds inside it are worth
/// telling apart. The first row is a key with no sink at all in this binary.
/// The `cfg!` rows are keys whose sink exists but is compiled out here:
/// their flags exit(2) when the feature is absent, so expanding into one would
/// turn a valid stock config into a node that refuses to start — which is what
/// the round measured its own first cut doing.
///
/// R2081 (open-debt item 208) — MOVED out of the test module, because the
/// runtime report needs the same list the gate checks. The `honoured` line said
/// what the READER took from the file and nothing about what the NODE does with
/// it, so an operator had to diff it against the `argv +=` line beside it by
/// hand. Two copies of this list would have been two answers to "did my setting
/// take effect"; one copy, read by both, is the point of the move.
/// WHY each `argv only` key is still `argv only`, one row per key.
///
/// R2165b (open-debt item 220) — the item had carried, in its own words, "the
/// three kinds of the remaining ones: (1) carried on the wire but not yet read
/// (2) not carried on the wire (3) already judged in some form by a session
/// leg — THESE THREE ARE NOT YET SEPARATED". While they are one undivided
/// blob, nothing can say which key the NEXT round should pick up, because
/// "wire it and it becomes wire-proven" and "no frame will ever carry this"
/// look identical from inside `argv only`.
///
/// Each row is `(key, kind, evidence)`, and the evidence is the point: a kind
/// asserted without one is the prose this project keeps having to unlearn.
/// The three kinds and what each row's evidence must NAME:
///
/// * `not-yet-read` — a frame DOES carry the effect, and no leg reads it yet.
///   Evidence names the upstream field or extension, so the claim can be
///   checked against `zenoh-protocol` rather than believed. Moving a key from
///   here to `CONFIG_KEYS_PROVEN_ON_THE_WIRE` is the work item 220 is asking
///   for; this kind is therefore the round-to-round queue.
/// * `off-wire` — no frame field carries it. Evidence names the flag the
///   expansion emits and WHERE the effect is instead visible (a socket
///   option, a timer, a file), plus the search that found no protocol field.
///   These will never leave via a dissector fixture, so counting them as
///   pending wire-work overstates the debt.
/// * `leg-judged` — a leg already observes the effect. Evidence names the
///   test function, so the claim dies if that function is renamed away.
///
/// ⛔ RESEMBLANCE IS NOT EVIDENCE. `transport/unicast/max_links` sits in the
/// same `transport/unicast/*` family as three keys already wire-proven, and
/// that is NOT why it is `not-yet-read`: it is there because upstream gates
/// the MultiLink extension on `max_links > 1` at two measured sites, so a
/// fixture pair of 1 and 3 shows the extension absent and present.
///
/// `#[cfg(test)]`, not merely feature-gated: this ledger is read by the gate
/// below and by nothing the shipped binary runs, and a `pub(crate)` const the
/// bin target never touches is dead code there — which this crate's lint
/// settings correctly refuse. Measured: the feature-gated form compiled under
/// `--bins <one test>` and failed the crate's own suite, because that builds
/// the binary WITHOUT `cfg(test)` as well.
#[cfg(all(test, feature = "zenoh-config"))]
pub(crate) const KIND_NOT_YET_READ: &str = "not-yet-read";
/// See `KIND_NOT_YET_READ`.
#[cfg(all(test, feature = "zenoh-config"))]
pub(crate) const KIND_OFF_WIRE: &str = "off-wire";
/// See `KIND_NOT_YET_READ`.
#[cfg(all(test, feature = "zenoh-config"))]
pub(crate) const KIND_LEG_JUDGED: &str = "leg-judged";

/// The split itself. See `KIND_NOT_YET_READ` for what an evidence must name.
#[cfg(all(test, feature = "zenoh-config"))]
pub(crate) const ARGV_ONLY_KIND_LEDGER: &[(&str, &str, &str)] = &[
    // ── (1) the wire carries it; nothing here reads it yet ──────────────
    //
    // ⚠ R2179 (open-debt item 220) RETIRED `mode` from this kind — it is
    // `wire` now, read as the InitSyn's `whatami` by
    // `every_key_proven_on_the_wire_is_in_the_frame_a_zenohd_would_receive`.
    // Its row's verdict ("① — one wiring away") was right and its ROUTE was
    // not: a fixture PAIR cannot name `mode`, because that leg's document
    // template already writes `mode` from the arm and a second one is a
    // `duplicate field` refusal. The leg grew an arm-varying shape instead,
    // and the three run-modes' whatami readings are required to differ.
    //
    // ⚠ R2204 (open-debt item 220) RETIRED `transport/unicast/max_links`, and
    // with it the LAST row of this kind. It is `wire` now, read as the InitSyn's
    // `multi_link` extension by
    // `every_key_proven_on_the_wire_is_in_the_frame_a_zenohd_would_receive`.
    // Its row was right that the frame carries the CAPABILITY and not the
    // number. What the register had added on top of it — that wz would first
    // have to implement upstream's RSA exchange — was REFUTED by the leg's own
    // per-arm dump: `multi_link` was already on the InitSyn of the
    // `--max-links 2` arm and of no other, because `peer_loop` picks
    // `dial_face_multilink` above a budget of one. The obstacle was the COMMAND
    // LINE, exactly as R2179 wrote: an argv-typed flag overrides the file, this
    // leg's arms typed one, and the fix was an arm that types none.
    //
    // ⚠ R2203 (open-debt item 220) RETIRED `timestamping/enabled` from this
    // kind — it is `wire` now, read as the `T` flag of a RELAYED Put by
    // `every_key_proven_on_the_wire_is_in_the_frame_a_zenohd_would_receive`.
    // Its row was right about the field (`zenoh-protocol` put.rs:50 behind the
    // flag at put.rs:43) and right that the mechanism had to be widened rather
    // than fitted with another fixture. What the row did not say is WHERE the
    // widening had to reach: not merely past the handshake, but past a node
    // with one link. Both forwarders spend the key at `forward_push` alone —
    // the inbound-Push path — so the subject is a three-node star and the
    // instrument is a tap on each of the middle node's two links, with the
    // inbound half proving a bare Put went in.
    //
    // ⚠ R2202 (open-debt item 220) RETIRED `transport/multicast/qos/enabled`
    // from this kind — it is `wire` now, read as the multicast JOIN beacon's
    // `qos` extension by
    // `every_key_proven_on_the_wire_is_in_the_frame_a_zenohd_would_receive`.
    // Its row's verdict was right in full, route included: it said the FIXTURES
    // mechanism had to be widened to read a frame it did not read, and that is
    // what the leg grew — a datagram observer beside the TCP acceptor. The one
    // thing the row did not say is that the key's effect exists in ONE run-mode,
    // wz spawning a multicast egress inside `run_router_hat` alone; the leg
    // DERIVES that from what each arm broadcast rather than excusing arms by
    // name, so an arm that starts beaconing is judged the moment it does.
    // ⚠ R2633 (open-debt item 220) — this kind is NOT empty any more, and that
    // is the honest entry rather than a regression: R2204 recorded the queue as
    // exhausted over the nine keys that existed then, and this round honours a
    // TENTH key whose effect a frame does carry. The queue reopening is what a
    // new wire-carried key is supposed to do to it.
    (
        "routing/router/linkstate/transport_weights",
        KIND_NOT_YET_READ,
        "expands to `--router-link-weight <zid>=<weight>`. The configured weight \
         rides the LinkState entry's per-link weight list — upstream writes it in \
         `zenoh/src/net/protocol/network.rs` @ `fn make_link_state` behind the \
         `H` option, and wz emits the same field — so a fixture pair of a \
         weighted and an unweighted router shows the option and the value. What \
         no leg does yet is drive it from the FILE: the flooded weight is read \
         off a frame today only by a unit test that calls the setter directly.",
    ),
    (
        "gateway/south",
        KIND_NOT_YET_READ,
        "expands to `--gateway-south <partition>`. A custom partition makes a \
         node announce each remote's bound in the OPEN `RemoteBound` extension \
         (wz-session-core/src/extbound.rs, upstream `open.rs` @ `let \
         ext_remote_bound`), and a stock node sends it under no other \
         configuration, so a fixture pair of the preset and a partition shows \
         the extension absent and present. No leg reads it off a frame yet: the \
         router's zenohd witness (`wz_south_partition_region_zenohd_interop`) \
         judges the ROUTING the partition causes, and a peer with a partition \
         has none.",
    ),
    // ── (2) no frame field carries it ───────────────────────────────────
    (
        "scouting/delay",
        KIND_OFF_WIRE,
        "expands to `--scouting-delay`. How long THIS peer's application waits \
         for its dialled peers before it starts: a local start barrier, and no \
         frame any peer receives carries it.",
    ),
    (
        "open/return_conditions/connect_scouted",
        KIND_OFF_WIRE,
        "expands to `--connect-scouted`. Whether this peer's application waits \
         for its dialled peers at all: the same local start barrier, switched \
         off, and equally absent from the wire.",
    ),
    (
        "connect/timeout_ms",
        KIND_OFF_WIRE,
        "expands to `--connect-timeout`. A local dial deadline: it decides how \
         long THIS node waits before giving up, and a peer that never saw the \
         attempt cannot carry it. A handshake that succeeds looks the same at \
         any timeout.",
    ),
    (
        "connect/exit_on_failure",
        KIND_OFF_WIRE,
        "expands to `--connect-exit-on-failure`. A local policy about what the \
         PROCESS does when dialling fails; its effect is an exit status, \
         observed by whoever started the node and by no frame.",
    ),
    (
        "listen/timeout_ms",
        KIND_OFF_WIRE,
        "expands to `--listen-timeout`. The listen-side mirror of \
         `connect/timeout_ms`: a local deadline on binding, visible as whether \
         the socket came up in time.",
    ),
    // R2925 — the queue sizes and the two congestion waits. Local capacity and
    // local deadlines: they decide how much THIS node buffers per priority and
    // how long a sender waits before dropping or closing, and a peer sees only
    // the consequence (a message that never came, a session closed as
    // unresponsive), never the number. Judged in the runtime crate by
    // `session_glue`'s `link_congestion_tests` and `writer_queue`'s tests.
    (
        "transport/link/tx/queue/size/control",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-control`. How many batches the Control \
         queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/real_time",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-real-time`. How many batches the RealTime \
         queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/interactive_high",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-interactive-high`. How many batches the \
         InteractiveHigh queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/interactive_low",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-interactive-low`. How many batches the \
         InteractiveLow queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/data_high",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-data-high`. How many batches the DataHigh \
         queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/data",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-data`. How many batches the Data queue \
         holds on each link, and the size of the ONE queue a non-QoS session \
         has: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/data_low",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-data-low`. How many batches the DataLow \
         queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/size/background",
        KIND_OFF_WIRE,
        "expands to `--tx-queue-size-background`. How many batches the \
         Background queue holds on each link: local capacity no frame carries.",
    ),
    (
        "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
        KIND_OFF_WIRE,
        "expands to `--wait-before-drop-us`. How long a droppable message waits \
         for room before it is dropped: a local deadline whose only trace is a \
         message that never left.",
    ),
    (
        "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
        KIND_OFF_WIRE,
        "expands to `--max-wait-before-drop-fragments-us`. How far the fragments \
         of a droppable chain may extend its deadline: a local bound whose trace \
         is at most a Drop stop fragment, which carries no number.",
    ),
    (
        "transport/link/tx/queue/congestion_control/block/wait_before_close",
        KIND_OFF_WIRE,
        "expands to `--wait-before-close-us`. How long a blocking message waits \
         for room before the session is closed as unresponsive: a local \
         deadline, visible only as the Close it ends in.",
    ),
    (
        "transport/link/tx/queue/batching/enabled",
        KIND_LEG_JUDGED,
        "expands to `--tx-batching`. Its effect is how many messages a frame carries, and \
         `a_session_without_batching_sends_each_message_as_a_frame_of_its_own` in the \
         runtime's session_glue.rs reads it off the frames a link is handed: one frame of \
         three with batching on, three frames of one with it off.",
    ),
    (
        "transport/link/tx/queue/batching/time_limit",
        KIND_LEG_JUDGED,
        "expands to `--tx-batching-time-limit-ms`. A local bound on how long the writer \
         holds a stream back, read off the runtime's timer by \
         `the_writer_holds_a_stream_back_for_the_batching_bound_and_no_longer` in \
         writer_queue.rs: the stated bound while a producer keeps staging, nothing at zero.",
    ),
    (
        "transport/link/tx/queue/allocation/mode",
        KIND_LEG_JUDGED,
        "expands to `--tx-queue-allocation`. Local memory no frame carries: \
         `an_init_queue_holds_its_batches_before_the_first_frame_and_a_lazy_one_none` in \
         writer_queue.rs counts the batches a shaped queue holds before its first frame, \
         every lane's under init and none under lazy.",
    ),
    (
        "transport/link/rx/max_message_size",
        KIND_OFF_WIRE,
        "expands to `--rx-max-message-size`. The largest message a session \
         rejoins from fragments: a local bound no frame carries, visible only as \
         a fragmented message that is not delivered.",
    ),
    (
        "transport/link/rx/buffer_size",
        KIND_OFF_WIRE,
        "expands to `--rx-buffer-size`. The read storage each stream link pools: a \
         local resource no frame carries, visible only as the pool a wired link \
         holds, which a_sessions_rx_buffer_size_sizes_the_pool_of_the_link_it_wires \
         reads.",
    ),
    // R2758 — OFF-WIRE and not leg-judged, and the distinction is the point.
    // The bound IS judged by a leg, but that leg lives in the cooperative engine
    // (`wz-capi-coop`, `a_connection_past_max_faces_is_closed_unread`), while
    // this ledger classes what a FRAME can show. Nothing a peer receives
    // differs: it is admitted, or its link closes, and a link closing is what
    // every other refusal looks like too.
    (
        "transport/unicast/max_sessions",
        KIND_OFF_WIRE,
        "reaches both `FaceSources` sites off the live `WzConfig` (runner.rs, \
         the `--peer` mesh loop and the router-hat). A local admission policy: \
         the accept loop compares it against its own faces table and drops the \
         face past it, witnessed by `max_sessions_refuses_the_peer_past_the_ \
         bound` in accept_loop.rs. A refused peer sees its link close, which \
         no frame field distinguishes from any other close.",
    ),
    // OFF-WIRE for its unicast twin's reason, more so: a member turned away is sent nothing at
    // all, since upstream ignores the Join (`io/zenoh-transport/src/multicast/rx.rs` @
    // `Ignoring Join on {} from peer: {}. Max sessions reached: {}.`), and so does wz.
    (
        "transport/multicast/max_sessions",
        KIND_OFF_WIRE,
        "expands to `--multicast-max-sessions`, which the router-hat's group face \
         takes as its dispatcher's cap (multicast_glue.rs, `serve_group_face`). A \
         local admission bound: the table grows to it and ignores the Join of a \
         member past it, witnessed by `a_growing_table_admits_past_its_rows_to_the_\
         stated_cap` in wz-session-core's multicast_dispatch.rs. The member turned \
         away is sent nothing, so no frame carries the bound.",
    ),
    (
        "transport/unicast/open_timeout",
        KIND_LEG_JUDGED,
        "expands to `--open-timeout-ms`. A local deadline on one open, the dial and \
         the handshake together, read off the clock by \
         `an_open_that_does_not_complete_ends_at_the_open_bound` in the runtime's \
         tests/connect_and_open_session.rs: \
         an open against a peer that never answers ends at the bound, before the \
         handshake's own window.",
    ),
    (
        "listen/retry",
        KIND_OFF_WIRE,
        "expands to `--listen-retry`. How often binding is re-attempted; like \
         `connect/retry`, a bind that eventually succeeds is \
         indistinguishable from one that succeeded first time.",
    ),
    (
        "listen/exit_on_failure",
        KIND_OFF_WIRE,
        "expands to `--listen-exit-on-failure`. The listen-side mirror of \
         `connect/exit_on_failure`: an exit status, not a field.",
    ),
    (
        "routing/interests/timeout",
        KIND_OFF_WIRE,
        "expands to `--interest-timeout`. A local timer bounding how long a \
         pending interest is kept before collection. What a peer sees is the \
         interest itself; when this node gives up on one is its own \
         bookkeeping.",
    ),
    (
        "scouting/multicast/listen",
        KIND_OFF_WIRE,
        "expands to `--scout-listen`. Whether this node ANSWERS scouts, so \
         its effect is the presence or absence of a reply on the multicast \
         socket — a different socket from the unicast session the handshake \
         fixtures read, and an absence rather than a value.",
    ),
    (
        "scouting/multicast/autoconnect",
        KIND_OFF_WIRE,
        "expands to `--scout-autoconnect`. Which discovered roles this node \
         dials; the same shape as `connect/endpoints`, deciding WHETHER a \
         link is attempted, so a frame reader sees a connection or no \
         connection and never the setting.",
    ),
    (
        "scouting/multicast/autoconnect_strategy",
        KIND_OFF_WIRE,
        "expands to `--scout-autoconnect-strategy`. How those dials are \
         ordered and retried — again a property of which links exist rather \
         than of what any link carries.",
    ),
    (
        "connect/endpoints",
        KIND_OFF_WIRE,
        "expands to `--connect`. It decides WHICH peer is dialled, so its \
         effect is the existence of a link rather than a value inside one; a \
         dissector reading a frame cannot see a connection that was never \
         attempted.",
    ),
    (
        "listen/endpoints",
        KIND_OFF_WIRE,
        "expands to `--listen`. Same shape as `connect/endpoints`: it decides \
         which socket is bound, which is observable as a reachable address \
         and not as a field.",
    ),
    (
        "scouting/multicast/enabled",
        KIND_OFF_WIRE,
        "expands to `--scout`, the master switch. Its effect is whether \
         multicast scouting happens at all, on a different socket from the \
         unicast session the handshake fixtures read.",
    ),
    (
        "scouting/multicast/address",
        KIND_OFF_WIRE,
        "expands to `--scout-addr`. A multicast GROUP address is a property \
         of the socket the datagram is sent to, not a field inside any zenoh \
         frame.",
    ),
    (
        "scouting/multicast/interface",
        KIND_OFF_WIRE,
        "expands to `--scout-iface`. Which local interface the multicast \
         socket binds is visible in the host's routing, never in a frame.",
    ),
    (
        "scouting/multicast/ttl",
        KIND_OFF_WIRE,
        "expands to `--scout-ttl`. The TTL is an IP HEADER field set on the \
         socket, one layer below anything zenoh's own dissector names.",
    ),
    (
        "scouting/timeout",
        KIND_OFF_WIRE,
        "expands to `--scout-timeout-ms`. A local timer bounding how long \
         scouting waits; its effect is when the node gives up, which no peer \
         is told.",
    ),
    (
        "queries_default_timeout",
        KIND_OFF_WIRE,
        "expands to `--query-timeout-ms`. A local timer on the querier side. \
         The register already noted this key is witnessed only as far as the \
         argv string, and the reason it stops there is that nothing on the \
         wire states it.",
    ),
    (
        "connect/retry",
        KIND_OFF_WIRE,
        "expands to `--connect-retry`. Retry timing changes WHEN a dial is \
         re-attempted; a successful handshake looks identical whether it was \
         the first attempt or the fourth.",
    ),
    // R2627 — the pubkey identity, and the two halves of ONE key pair take
    // DIFFERENT kinds. That is the point of classifying by the frame rather than
    // by resemblance: all four are "pubkey config keys" and a row copied from the
    // dictionary below would call every one `off-wire`, which is false for two.
    (
        "transport/auth/pubkey/private_key_file",
        KIND_OFF_WIRE,
        "expands to NO flag: this binary carries --acl-deny, --downsample and \
         --max-payload and no auth flag. Off-wire even where a sink exists: the \
         private key decrypts the responder's challenge locally and no frame \
         field carries it. OpenSyn is \
         `io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `nonce_encrypted_with_bob_pubkey` \
         -- encrypted under the RESPONDER's key, so its effect is visible only \
         as the responder accepting or closing, never as a readable field.",
    ),
    (
        "transport/auth/pubkey/private_key_pem",
        KIND_OFF_WIRE,
        "expands to NO flag: this binary carries --acl-deny, --downsample and \
         --max-payload and no auth flag. The same key as private_key_file, \
         supplied inline, so the same frame analysis: OpenSyn carries \
         `io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `nonce_encrypted_with_bob_pubkey` \
         and never the private key.",
    ),
    (
        "transport/auth/pubkey/public_key_file",
        KIND_NOT_YET_READ,
        "a frame DOES carry it: the initiator writes its public key into the \
         Z_EXT_AUTH pubkey sub-extension of InitSyn, \
         `io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `pub(crate) alice_pubkey: ZPublicKey,` \
         as two ZBufs (n, then e). No \
         leg reads a CONFIG-sourced key off that frame yet, and this binary \
         expands it to NO flag (--acl-deny, --downsample, --max-payload only).",
    ),
    (
        "transport/auth/pubkey/public_key_pem",
        KIND_NOT_YET_READ,
        "a frame DOES carry it: the same public key as public_key_file, \
         supplied inline, written into InitSyn at \
         `io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `pub(crate) alice_pubkey: ZPublicKey,` \
         -- no leg reads a config-sourced \
         key off that frame; this binary expands it to NO flag (--acl-deny and \
         the other two access knobs are its only access flags).",
    ),
    (
        "transport/auth/usrpwd/dictionary_file",
        KIND_OFF_WIRE,
        "expands to NO flag. This binary carries the three access knobs \
         --acl-deny, --downsample and --max-payload and no auth flag at all, \
         so the key is pinned in `config_keys_the_demo_drops()` and its \
         decision site records NoSinkInThisBuild. Off-wire even where a sink \
         DOES exist: the dictionary is a responder's local credential store, \
         read to decide whether a handshake succeeds, and the frames carry a \
         username and an HMAC rather than the store or its path.",
    ),
    (
        "transport/auth/usrpwd/user",
        KIND_NOT_YET_READ,
        "a frame DOES carry it: the initiator writes the user name into the OpenSyn \
         usrpwd sub-extension, \
         `io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `user: user.to_vec(),`. \
         No leg reads a CONFIG-sourced user off that frame yet, and this binary \
         expands it to NO flag (--acl-deny, --downsample and --max-payload are its \
         only access flags) and has no auth plane to present it with, so the key is \
         pinned in `config_keys_the_demo_drops()`.",
    ),
    (
        "transport/auth/usrpwd/password",
        KIND_OFF_WIRE,
        "expands to NO flag (--acl-deny, --downsample and --max-payload are this \
         binary's only access flags), and it has no auth plane to present it with \
         (it is pinned in `config_keys_the_demo_drops()`). Off-wire even where a \
         sink DOES exist: the password never travels, only an HMAC of it keyed by \
         the responder's nonce, \
         `io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `let hmac = hmac::sign(&key, password)`.",
    ),
    (
        "downsampling",
        KIND_OFF_WIRE,
        "expands to NO flag, for its sibling's reason one level deeper. The \
         binary carries `--downsample` with `--downsample-freq` and two subject \
         axes, but that states ONE rule of a fixed shape while upstream's key is \
         a list of ITEMS each holding its own list of rate rules, so no argv \
         spells the document; the key is pinned in \
         `config_keys_the_demo_drops()` and its decision site records \
         NoSinkInThisBuild. Off-wire for the separate reason that would hold even \
         with a richer flag: downsampling is a local admission decision about a \
         message's RATE, so the frames carry the messages it admits or drops, \
         never the rule that paced them.",
    ),
    (
        "access_control/default_permission",
        KIND_OFF_WIRE,
        "expands to NO flag. This binary's one ACL flag is --acl-deny, which \
         states a deny list against every peer, so nothing in argv can carry a \
         default verdict alongside a rule set the flag cannot state either; the \
         key is pinned in `config_keys_the_demo_drops()` and its decision site \
         records NoSinkInThisBuild. Off-wire for the reason every access \
         verdict is: the decision is local and the frames carry the messages it \
         admits or drops, never the policy that judged them.",
    ),
    (
        "access_control/enabled",
        KIND_OFF_WIRE,
        "expands to NO flag, and dropping it is what keeps the other four \
         honest: turning enforcement on while the rules, subjects and policies \
         cannot be expanded would leave a node enforcing its default verdict \
         against every message and nothing else. This binary's only ACL flag is \
         --acl-deny, and what the switch does upstream is \
         `zenoh/src/net/routing/interceptor/access_control.rs` @ `if acl_config.enabled {` -- an \
         enforcer is built only inside `if acl_config.enabled`, and the default \
         is false. Pinned in `config_keys_the_demo_drops()`, decision site \
         records NoSinkInThisBuild. Off-wire: the switch changes which messages \
         exist on the wire, never appearing on it.",
    ),
    (
        "access_control/policies",
        KIND_OFF_WIRE,
        "expands to NO flag: it is the JOIN of rule ids to subject ids and this \
         binary has no argv for either side of it -- --acl-deny states a deny \
         keyexpr and names no rule and no subject -- let alone the join. \
         Upstream resolves it at \
         `zenoh/src/net/routing/interceptor/authorization.rs` @ `does not exist in rules list` \
         -- a policy naming an id no rule defines refuses the whole subtree. Pinned \
         in `config_keys_the_demo_drops()`, decision site records \
         NoSinkInThisBuild. Off-wire for its siblings' reason: an access \
         decision is local and the frames carry its outcome, not its rule.",
    ),
    (
        "access_control/rules",
        KIND_OFF_WIRE,
        "expands to NO flag. --acl-deny states a deny keyexpr and nothing else, \
         while one upstream rule carries an id, a keyexpr list, a message-kind \
         list, an optional flow list and a permission -- so no argv spells even \
         a one-rule document. Pinned in `config_keys_the_demo_drops()`, \
         decision site records NoSinkInThisBuild. Off-wire: local decision, and \
         the frames carry what it admitted or dropped.",
    ),
    (
        "access_control/subjects",
        KIND_OFF_WIRE,
        "expands to NO flag, and this is the axis the demo's flag lacks most \
         completely: --acl-deny applies to EVERY peer, while a subject narrows \
         by zid, interface, username, link protocol and certificate name. \
         Pinned in `config_keys_the_demo_drops()`, decision site records \
         NoSinkInThisBuild. Off-wire: the subject is resolved from the face the \
         node already has, never carried in a frame.",
    ),
    (
        "low_pass_filter",
        KIND_OFF_WIRE,
        "expands to NO flag, and the reason is not an absent plane. This binary \
         HAS the low-pass knob -- `--max-payload <bytes>` -- but it states ONE \
         global cap with no selector, while upstream's key is a LIST of filters \
         each carrying its own key expressions, message kinds, flows and subject \
         axes. No argv spells that, so the key is pinned in \
         `config_keys_the_demo_drops()` and its decision site records \
         NoSinkInThisBuild. Off-wire for a separate reason that would hold even \
         with a richer flag: a low-pass filter is a local admission decision \
         about a message's SIZE, so the frames carry the message it admits or \
         drops, never the rule that judged it.",
    ),
    (
        "transport/link/tls/root_ca_certificate",
        KIND_OFF_WIRE,
        "expands to `--tls-ca` and `--quic-ca`, one per link built. A trust \
         store consulted BENEATH zenoh, during the TLS handshake; its effect is \
         whether a zenoh frame is exchanged at all, not what any frame contains.",
    ),
    (
        "transport/link/tls/listen_certificate",
        KIND_OFF_WIRE,
        "expands to `--tls-cert` and `--quic-cert`, one per link built. Same \
         layer as `--tls-ca`: the certificate travels in the TLS handshake, \
         which is not a zenoh frame and is not what this tree's dissector reads.",
    ),
    (
        "transport/link/tls/listen_private_key",
        KIND_OFF_WIRE,
        "expands to `--tls-key` and `--quic-key`, one per link built. A private \
         key is by construction never on any wire; its effect is whether the \
         TLS handshake completes.",
    ),
    // The mutual-TLS half of the tls block. The demo has no flag for any of the four (its TLS
    // flags are --tls-ca, --tls-cert and --tls-key), so each is pinned in
    // `config_keys_the_demo_drops()`; what each would change is the TLS handshake, which no
    // zenoh frame carries.
    (
        "transport/link/tls/connect_certificate",
        KIND_OFF_WIRE,
        "expands to NO flag (the TLS flags are --tls-ca, --tls-cert and --tls-key). \
         A client certificate rides the TLS handshake's Certificate record, under \
         every zenoh frame; its effect is whether a listener that asks for one \
         accepts the dial.",
    ),
    (
        "transport/link/tls/connect_private_key",
        KIND_OFF_WIRE,
        "expands to NO flag (the TLS flags are --tls-ca, --tls-cert and --tls-key). \
         A private key is by construction never on any wire; its effect is whether \
         the dialer can prove the certificate it presents.",
    ),
    (
        "transport/link/tls/enable_mtls",
        KIND_OFF_WIRE,
        "expands to NO flag (the TLS flags are --tls-ca, --tls-cert and --tls-key). \
         Its effect is the TLS CertificateRequest a listener sends, and whether a \
         dial without a certificate is refused, under every zenoh frame.",
    ),
    (
        "transport/link/tls/verify_name_on_connect",
        KIND_OFF_WIRE,
        "expands to NO flag (the TLS flags are --tls-ca, --tls-cert and --tls-key). \
         Its effect is whether a dialer accepts a server certificate whose name is \
         not the endpoint's host, decided in the TLS handshake under every zenoh frame.",
    ),
    (
        "transport/link/tls/close_link_on_expiration",
        KIND_OFF_WIRE,
        "expands to `--link-config <kind>#close_link_on_expiration=true` for tls, quic \
         and quic-datagram. Its effect is the link ending when the peer's certificate \
         chain expires, visible as the link lost with a certificate-expired cause, \
         which an_expiring_peer_chain_closes_a_tls_link_whose_kind_asked_for_it reads; \
         no zenoh frame carries the flag.",
    ),
    (
        "transport/link/protocols",
        KIND_OFF_WIRE,
        "expands to NO flag: the demo opens every link kind it was built with and \
         names its endpoints with --listen and --connect. The whitelist decides which \
         of the given endpoints a node opens, which is visible as the sockets it \
         binds and dials; no frame carries the list.",
    ),
    // A frame DOES carry the effect of `qos/network`: the rule rewrites the QoS extension of the
    // messages a node forwards, as upstream's interceptor sets each field of it.
    (
        "qos/network",
        KIND_NOT_YET_READ,
        "a frame DOES carry it: the rule rewrites the QoS extension of a matched message, \
         `zenoh/src/net/routing/interceptor/qos_overwrite.rs` @ `qos.set_is_express(e);`. \
         No leg reads a CONFIG-sourced overwrite off a forwarded frame yet, and this \
         binary expands it to NO flag (--acl-deny, --downsample and --max-payload are \
         its only interceptor flags), so the key is pinned in \
         `config_keys_the_demo_drops()`.",
    ),
    // R2593 — the four per-link-kind socket buffers. A socket option, so no
    // zenoh frame carries any of them; the witness reads the kernel instead.
    (
        "transport/link/tcp/so_rcvbuf",
        KIND_OFF_WIRE,
        "expands to `--link-config tcp#so_rcvbuf=<n>`. SO_RCVBUF on the tcp \
         socket, visible as the SYN's window scale and the socket's `rb` in \
         `ss`, which socket_buffers_reach_the_kernel_as_zenohd_sets_them reads; \
         no field in commons/zenoh-protocol carries a buffer size.",
    ),
    (
        "transport/link/tcp/so_sndbuf",
        KIND_OFF_WIRE,
        "expands to `--link-config tcp#so_sndbuf=<n>`. SO_SNDBUF on the tcp \
         socket, visible only as the socket's `tb` in `ss`; no zenoh frame \
         field carries it.",
    ),
    (
        "transport/link/tls/so_rcvbuf",
        KIND_OFF_WIRE,
        "expands to `--link-config tls#so_rcvbuf=<n>`. SO_RCVBUF on the TCP \
         socket under a tls link, the same kernel-side effect as tcp's.",
    ),
    (
        "transport/link/tls/so_sndbuf",
        KIND_OFF_WIRE,
        "expands to `--link-config tls#so_sndbuf=<n>`. SO_SNDBUF on the TCP \
         socket under a tls link, the same kernel-side effect as tcp's.",
    ),
    (
        "transport/link/unixpipe/file_access_mask",
        KIND_OFF_WIRE,
        "expands to `--link-config unixpipe#file_mask=<n>`. The mode every FIFO of \
         a unixpipe link is created with, visible as the permission bits of the \
         nodes on disk, which the_file_mask_reaches_every_fifo_the_link_creates \
         reads; no field in commons/zenoh-protocol carries a file mode.",
    ),
    (
        "namespace",
        KIND_OFF_WIRE,
        "expands to `--namespace`. MEASURED, and this is a search result \
         rather than a deduction: no field in commons/zenoh-protocol names a \
         namespace. A future round that finds the prefix inside the key \
         expressions a node emits should MOVE this row rather than argue with \
         it — the evidence names the search so it can be overturned.",
    ),
    (
        "routing/peer/mode",
        KIND_OFF_WIRE,
        "expands to `--peer-mode`. MEASURED the same way: no PeerMode or \
         linkstate spelling occurs anywhere in commons/zenoh-protocol, so \
         the routing strategy is a local behaviour and not an announced one. \
         Overturn by naming the field, not by asserting one exists.",
    ),
    // ── (3) a leg already observes the effect ───────────────────────────
    (
        "timestamping/drop_future_timestamp",
        KIND_LEG_JUDGED,
        "wz_router_hat_told_to_drop_future_timestamps_delivers_nothing, \
         wz-integration-tests/tests/wz_router_hlc_stamp_to_pico_zsub.rs, \
         drives a real zenoh-linked publisher at +10s through a wz router-hat \
         told `--drop-future-timestamp true` and requires a REAL zenoh-pico \
         subscriber to receive NOTHING. ⚠ It is `leg-judged` and not \
         `not-yet-read` on purpose: the effect of this key is an ABSENCE, so no \
         frame field can ever carry it — a dissector fixture has nothing to \
         look at. Its control is one argv word (drop the flag and the identical \
         Put arrives re-stamped), which is what makes the absence attributable.",
    ),
    (
        "adminspace/enabled",
        KIND_LEG_JUDGED,
        "apfull_adminspace_plane_decoded_by_a_real_pico_z_get, in \
         wz-integration-tests/tests/apfull_adminspace_pico_interop.rs, drives \
         the adminspace with a REAL pico z_get and decodes the reply, which \
         is the effect of the key rather than its value. A `--config` run \
         hosts that adminspace whatever the key says, as zenohd does, so the \
         key's `false` is reported overridden rather than applied.",
    ),
    (
        "adminspace/permissions/read",
        KIND_LEG_JUDGED,
        "apfull_adminspace_read_gate_denies_every_leg_to_a_real_pico_z_get, \
         same file: the deny direction is exercised against a real pico, so \
         the key's effect is observed by its refusal.",
    ),
    (
        "adminspace/permissions/write",
        KIND_LEG_JUDGED,
        "two legs in that file, one per direction: \
         apfull_adminspace_write_applied_and_observed_by_a_real_pico and \
         apfull_adminspace_write_gate_refuses_an_unpermitted_pico_put.",
    ),
    // R2788 — `plugins`. The storages a section declares DO put frames on the
    // wire (a capture subscriber and a queryable per storage), but those frames
    // are the storage's, not the key's: what the key does is make a storage
    // SERVE, and that is observed end to end rather than read off a field.
    (
        "plugins_loading/enabled",
        KIND_OFF_WIRE,
        "expands to `--cfg plugins_loading/enabled:<bool>` on a `--coop-engine \
         --storage-host` run. Whether a plugin the section names with no path is \
         looked up, visible as that plugin left declared or searched for in \
         `plugins_loading/search_dirs`, which \
         a_plugin_named_without_a_path_is_not_looked_up_while_loading_is_off in \
         wz-zenoh's plugins manager reads; no zenoh frame carries it.",
    ),
    (
        "plugins",
        KIND_LEG_JUDGED,
        "expands to `--plugins <section>` on a `--storage-host` run, typed or \
         selected by a peer-mode file that declares a storage; \
         wz_storage_host_plugins_section_from_a_config_file_serves_via_pico, in \
         wz-integration-tests/tests/wz_storage_host_plugins_section_pico.rs, \
         starts the host on a FILE naming one storage and requires a REAL pico \
         client to read the storage's status and then its own put back, and \
         wz_storage_host_from_a_config_file_alone_hosts_its_storage_and_applies_its_listen_endpoint, in \
         wz_storage_host_from_config_alone.rs, starts it on the file with no run \
         flag at all.",
    ),
    // The aggregates are carried by the declarations themselves: the key a
    // `DeclSubscriber` and a subscribers `Interest` name, and how many of them go.
    (
        "aggregation/subscribers",
        KIND_NOT_YET_READ,
        "expands to `--aggregation-subscribers <list>`. A frame DOES carry it: the \
         DeclSubscriber a subscriber under an aggregate sends names the aggregate, \
         and the subscribers under it send one between them \
         (`zenoh/src/api/session.rs` @ `.aggregated_subscribers`). The session's \
         own count is judged by subscribers_under_one_aggregate_put_one_declaration_on_the_wire; \
         no leg reads a CONFIG-sourced aggregate off a node's frame yet.",
    ),
    (
        "aggregation/publishers",
        KIND_NOT_YET_READ,
        "expands to `--aggregation-publishers <list>`. A frame DOES carry it: the \
         subscribers Interest a publisher under an aggregate sends names the \
         aggregate, one for all of them \
         (`zenoh/src/api/session.rs` @ `.aggregated_publishers`). The session's own count is judged by \
         publishers_under_one_aggregate_ask_with_one_interest; no leg reads a \
         CONFIG-sourced aggregate off a node's frame yet.",
    ),
    // Which per-key series a node's metrics carry: a counter, which no frame
    // carries.
    (
        "stats/filters",
        KIND_OFF_WIRE,
        "expands to `--stats-filters <list>`. Each payload a session sends or \
         receives is counted again under every filter its key expression meets, \
         visible only in the metrics document an adminspace serves, as the \
         per-key payload family's `key` label; no frame field carries it. Judged \
         by a_session_counts_its_payloads_under_the_stats_filters_they_meet in \
         wz-runtime-tokio's session tests.",
    ),
    // Which library a plugin named without a `__path__` loads from: a search of
    // the file system, which no frame carries.
    (
        "plugins_loading/search_dirs",
        KIND_OFF_WIRE,
        "expands to `--cfg plugins_loading/search_dirs:<list>` on a `--coop-engine \
         --storage-host` run. The list decides which directory a plugin named \
         without a path is loaded from, visible only as the plugin that starts; no \
         frame field carries it. Judged by \
         a_plugin_named_without_a_path_is_found_in_the_search_dirs in wz-zenoh's \
         plugins manager.",
    ),
    // §5.23 `adminspace-core` — `metadata`. The value travels in the REPLY to an
    // admin GET of the node's root key, and that reply is what the leg reads.
    (
        "metadata",
        KIND_LEG_JUDGED,
        "expands to `--metadata <value>` on a run that hosts an adminspace; \
         wz_storage_host_serves_its_config_metadata_as_zenohd_does, in \
         wz-integration-tests/tests/wz_storage_host_metadata_matches_zenohd.rs, \
         starts the host on a FILE and requires a REAL pico client to read the \
         same bytes from it that it reads from a stock zenohd holding the value.",
    ),
];

#[cfg(feature = "zenoh-config")]
pub(crate) fn config_keys_the_demo_drops() -> Vec<&'static str> {
    // R2145 (open-debt item 209) — `scouting/multicast/enabled` LEFT this list.
    // It was the only row here naming a key with no sink at all rather than a
    // sink this build compiles out, and the sentence that kept it -- the demo's
    // `--scout` is a role, the key is reachability -- is true of `--scout` and
    // says nothing about the keys the FILE asks for. Upstream gates exactly
    // those on it (`orchestrator.rs:213`), so it now withholds them; see the
    // master switch in `expand_stock_zenoh_config`.
    // R2627 — the UNCONDITIONAL rows are the initializer rather than a run of
    // `push`es: adding the four pubkey rows as pushes made clippy's
    // `vec_init_then_push` fire on this function under `--features zenoh-config
    // -D warnings`. The rows and their comments are unchanged, only where they
    // are written.
    let mut out: Vec<&'static str> = vec![
        // R2568 — the FIRST kind again, and the first row of it since R2145: a
        // key with no sink AT ALL in this binary, which the doc above calls a
        // legitimate state that has to be written down rather than hidden behind
        // a report that calls it honoured. UNCONDITIONAL on purpose — there is no
        // build of THIS binary in which the sink appears, so a `cfg!` guard would
        // be a claim about a feature that does not exist here.
        //
        // MEASURED: `wz-ap-demo` names `usrpwd` and `extauth` ZERO times and its
        // manifest carries no `access-extauth-*` feature. It holds the three
        // §5.16 interceptor knobs (`--acl-deny` / `--downsample` /
        // `--max-payload`) and no auth plane, so the dictionary that builds a
        // RESPONDER's credential store has nothing here to build.
        //
        // ⚠ NOT the R2145 case, and the difference is the whole reason this row
        // is honest. `scouting/multicast/enabled` left this list because the demo
        // genuinely should have honoured it — upstream gates real keys on it, so
        // the demo now withholds them. Nothing here is withheld on the
        // dictionary: the plane it configures is absent, not ignored.
        "transport/auth/usrpwd/dictionary_file",
        // The INITIATOR half of the same plane: `user` and `password` are what a node
        // presents when it dials, and this binary has no auth plane to present them
        // with (it dials with none), so they are the first kind for the dictionary's
        // reason. The C ABI session does act on them (`NodeAuth`); this is a statement
        // about THIS binary, which is why the reader honours the keys and this list
        // still names them.
        "transport/auth/usrpwd/user",
        "transport/auth/usrpwd/password",
        // The first kind, for the usrpwd rows' reason: the reader honours these keys because a
        // C ABI session and a router node act on them, and this binary has no flag that spells
        // any of them. Its TLS flags are the three of the server side and the CA
        // (`--tls-ca`, `--tls-cert`, `--tls-key`), it dials without a client certificate and
        // opens every link kind it was built with, and none of its interceptor flags rewrites
        // the QoS of a message. UNCONDITIONAL for the dictionary's reason: no build of this
        // binary has the sink.
        "transport/link/tls/connect_certificate",
        "transport/link/tls/connect_private_key",
        "transport/link/tls/enable_mtls",
        "transport/link/tls/verify_name_on_connect",
        "transport/link/protocols",
        "qos/network",
        // R2650 — `low_pass_filter`, and a THIRD kind again: the plane is here and
        // the sink exists, but it cannot carry what the document says.
        //
        // Upstream's key is a LIST of filters, each with its own key expressions,
        // message kinds, flows and subject axes. The demo's §5.16 knob is
        // `--max-payload <bytes>`: ONE global cap with no selector at all. There
        // is no argv that expands to a two-filter document, so the startup path
        // cannot state it.
        //
        // ⚠ The tempting half-measure is worse than dropping it: expanding only
        // when the list happens to hold ONE filter makes the demo's behaviour
        // depend on the document's LENGTH, and a second filter then vanishes with
        // nobody able to see that it did. A partial application no one can
        // observe is worse than a named drop, which is why this row exists rather
        // than a length check.
        //
        // NOT "reaches nothing": the key is honoured by the reader, has an
        // `apply_one_key` arm, and reaches a running node through the admin write
        // plane. What it does not reach is the STARTUP flag path, and that is the
        // distinction this list is for.
        "low_pass_filter",
        // R2651 — `downsampling`, the same THIRD kind as `low_pass_filter` above
        // and for the same reason at one more level of nesting. This binary DOES
        // carry the knob — `--downsample <keyexpr>` with `--downsample-freq` and
        // its two subject axes — but that flag set states ONE rule of a fixed
        // shape, while upstream's key is a list of ITEMS each carrying its own
        // list of rate rules. No argv spells a two-item document, let alone a
        // two-rule item.
        //
        // ⚠ Expanding only the one-item-one-rule case would make the demo's
        // behaviour depend on the document's shape, and everything past the first
        // rule would vanish unobserved. A partial application no one can see is
        // worse than a named drop, which is the whole reason this list exists.
        //
        // NOT "reaches nothing": the reader honours the key, `apply_one_key` has
        // an arm for it, and it reaches a running node through the admin write
        // plane. What it does not reach is the STARTUP flag path.
        "downsampling",
        // R2652 — the five `access_control/*` keys, the same THIRD kind as the
        // two interceptor rows above and the widest gap of the three.
        //
        // This binary's one ACL flag is `--acl-deny <keyexpr>`: a deny list
        // against EVERY peer, with no flow, no message kind and no subject.
        // Upstream's subtree is named rules joined to named subjects by named
        // policies, and a single `AclRule` needs four axes the flag cannot
        // name. So there is no argv that spells even a one-rule document, let
        // alone the join.
        //
        // ⚠ The two SCALARS are dropped for a reason of their own rather than
        // by association, because expanding them alone would be the half-measure
        // the rows above refuse in a sharper form: `enabled: true` with rules
        // the flag path could not carry would start a node enforcing
        // `default_permission` against every message and NOTHING else — a
        // default-deny document would take the node off the air, and a
        // default-allow one would silently enforce none of the denials it
        // states. Both are worse than a named drop.
        //
        // NOT "reaches nothing": the reader honours all five, `apply_one_key`
        // has an arm for each, and `acl_config_from_inputs` compiles them. What
        // they do not reach is the STARTUP flag path.
        "access_control/default_permission",
        "access_control/enabled",
        "access_control/policies",
        "access_control/rules",
        "access_control/subjects",
        // R2627 — the pubkey identity: the same FIRST kind as the dictionary and
        // on the same measurement, re-taken for these keys rather than inherited
        // from that row. `wz-ap-demo` still names `extauth` zero times and
        // carries no `access-extauth-*` feature, and
        // `ZenohNodeConfig::pubkey_pem_config` — the one mapping to the loader —
        // is gated on `access-extauth-pubkey`, so it is not even compiled into
        // this binary. The plane these keys configure is absent, not ignored.
        // UNCONDITIONAL for the reason given above.
        // ⚠ The ROLE argument that excepts the dictionary from the drop-in
        // fixture does NOT carry over (pubkey is mutual, so a client carries an
        // identity); only this "no sink in this binary" verdict does. The two are
        // different claims and these keys make one without the other.
        "transport/auth/pubkey/private_key_file",
        "transport/auth/pubkey/private_key_pem",
        "transport/auth/pubkey/public_key_file",
        "transport/auth/pubkey/public_key_pem",
    ];
    // R2626 — `timestamping/drop_future_timestamp`'s sink is a FORWARDER, and a
    // build with neither has nothing to hand the value to. The same union that
    // gates the field on `NodeTimestamping`, for the same reason: the two must
    // not drift, or this report would call a key honoured in a binary that
    // silently drops it.
    if !cfg!(any(feature = "routing-peer", feature = "router-hat-router")) {
        out.push("timestamping/drop_future_timestamp");
    }
    // `routing/interests/timeout`'s sink is the interest broker's deadline
    // (`--interest-timeout`), which a build without `routing-interest-pending-gc` does not
    // carry: the peer node brokers a client's interest to its gateways only with it.
    if !cfg!(feature = "routing-interest-pending-gc") {
        out.push("routing/interests/timeout");
    }
    if !cfg!(feature = "transport-qos") {
        out.push("transport/multicast/qos/enabled");
    }
    // `transport/multicast/max_sessions`'s sink is the router-hat's group face, which a build
    // without `router-multicast-faces` does not spawn.
    if !cfg!(feature = "router-multicast-faces") {
        out.push("transport/multicast/max_sessions");
    }
    // The certificate material, which upstream hands to the `tls/` and the `quic/` link alike:
    // its sinks are this binary's plumbing for either link (`apply_tls_ca`/`apply_tls_accept`
    // under `tls`, `apply_quic_ca`/`apply_quic_accept` under `quic`), and without either
    // feature the flags parse and change nothing. A reader built with a link this binary has no feature
    // for (a workspace build that unifies the runtime's) still reads the keys, so the
    // expansion site asks this list before the endpoints; a reader with neither link refuses
    // them by name.
    if !cfg!(any(feature = "tls", feature = "quic")) {
        out.push("transport/link/tls/root_ca_certificate");
        out.push("transport/link/tls/listen_certificate");
        out.push("transport/link/tls/listen_private_key");
    }
    // The `tls/` link's socket buffers. Their sink is the link itself, which the runtime
    // compiles under the same capability the reader reads them under, so the reader's own
    // answer is the guard: a build may carry the link without this binary's `tls` feature
    // (a dial whose locator brings its own material needs no flag), and that build sizes
    // its sockets by `--link-config tls#...` all the same.
    for key in [
        "transport/link/tls/so_rcvbuf",
        "transport/link/tls/so_sndbuf",
    ] {
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
            out.push(key);
        }
    }
    // R2203 (open-debt item 220) — the first row here whose flag does NOT
    // exit(2), and the reason it belongs anyway is what this list is actually
    // about: the doc above says these are "keys whose sink exists but is
    // compiled out here", and the SINK is the code that produces the effect, not
    // the flag that reaches it.
    //
    // MEASURED. `--timestamping` parses in every build and threads all the way
    // to `RouterForwarder::for_node`, which hands it to
    // `NodeHlc::for_node_by` — and without
    // `time-hlc` that type is ZERO-SIZED and `is_stamping()` returns `false`
    // unconditionally (`node_clock.rs`). So the flag is honoured, reported
    // APPLIED, and does NOTHING: the relayed Put comes out bare either way. The
    // wire sweep in `wz_reads_a_stock_zenohd_config` is what found it, by
    // reading `bare` for BOTH documents on a lane build that had every other
    // feature this key needs.
    //
    // ⚠ A SILENT no-op is a worse shape than the exit(2) rows below, not a
    // milder one: a refusal names the missing feature, while this reported the
    // key as taking effect. Putting it here is what makes the classification
    // honest in a narrow build AND what puts it under
    // `scripts/lib/config_key_fixture_gate.py`'s lane check, which now reds if
    // the lane that claims to read this key off the wire drops `time-hlc`.
    if !cfg!(feature = "time-hlc") {
        out.push("timestamping/enabled");
    }
    // R311y846 — the responder's flag exits(2) without its feature (the demo
    // says so and names the build), so a build without it must DROP the key
    // rather than expand into a refusal.
    if !cfg!(feature = "scouting-responder") {
        out.push("scouting/multicast/listen");
    }
    // R2788 — `plugins`' sink is a storage host, which runs the storage manager from the
    // section: the tokio engine's (`adminspace-config-hotreload`) or the cooperative engine's
    // (`engine-coop`, on a `--coop-engine` run). A build with neither has no such run-mode:
    // `--storage-host` exits(2) there.
    if !cfg!(any(
        feature = "adminspace-config-hotreload",
        feature = "engine-coop"
    )) {
        out.push("plugins");
    }
    // `plugins_loading/enabled`'s sink is the plugins manager of the cooperative storage host's
    // node, which only a build with `plugin-dynamic-loading` and `engine-coop` has. The manager
    // is `plugins_loading/search_dirs`' sink too, the directories its lookup searches.
    if !cfg!(all(
        feature = "plugin-dynamic-loading",
        feature = "engine-coop"
    )) {
        out.push("plugins_loading/enabled");
        out.push("plugins_loading/search_dirs");
    }
    // The aggregates' sink is every session's declare, which a build without the inclusion test
    // they are applied by does not have, and the stats filters' is the transport counters, which
    // a build without `transport-stats` does not have; this crate reads both off the runtime
    // rather than naming the runtime's features, which it does not declare.
    for key in [
        "aggregation/subscribers",
        "aggregation/publishers",
        "stats/filters",
    ] {
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
            out.push(key);
        }
    }
    // §5.23 `adminspace-core` — `metadata`'s sink is an adminspace host's
    // `local_data`, and this binary has four: `--peer` (`routing-peer`),
    // `--router-hat` (its admin host is `adminspace-router-linkstate`, not the
    // bare `router-hat-router`), `--storage-host`
    // (`adminspace-config-hotreload`) and the single-session client
    // (`adminspace-core`). The cooperative engine's sessions and storage host
    // (`engine-coop`) host it in their own configuration, whatever of those is
    // built. A build with none of them has nowhere to serve the value from.
    if !cfg!(any(
        feature = "routing-peer",
        feature = "adminspace-router-linkstate",
        feature = "adminspace-config-hotreload",
        feature = "adminspace-core",
        feature = "engine-coop"
    )) {
        out.push("metadata");
    }
    // R2633 — `--router-link-weight` is parsed by the `--router-hat` arm alone,
    // and the types it builds come from an OPTIONAL dependency the same feature
    // pulls in, so a build without it has no sink AND no parser. Same shape as
    // the responder row above.
    if !cfg!(feature = "router-hat-router") {
        out.push("routing/router/linkstate/transport_weights");
    }
    // R311y849 listed `connect/retry` here: `--connect-retry` was parsed by the
    // `--peer` and `--router-hat` arms only, and neither exists without its
    // feature, so a build with neither had no sink to expand into.
    //
    // R2158 (open-debt item 230) STRUCK that row rather than narrowing it. The
    // key's third sink — the client `--reconnect` supervisor — is in every
    // build, so there is no feature set left that drops it, and a row claiming
    // otherwise would be this list's own lie. The fixture the sweep drives moved
    // with it: `cli_for("connect/retry")` now names the invocation that has a
    // sink EVERYWHERE, which is what this list and that table have to agree
    // about.
    // R2141 — the multicast autoconnect plane needs BOTH features: `--peer` (the
    // only run mode that owns a dial-intent stream) and the scouting FSM that
    // fills it. A build missing either has no sink to expand into, and its flag
    // exits(2) naming the feature — the R311y844 rule.
    if !cfg!(all(feature = "scouting-active", feature = "routing-peer")) {
        out.push("scouting/multicast/autoconnect");
        out.push("scouting/multicast/autoconnect_strategy");
    }
    // R2159 (open-debt item 229) — the five connection-retry LIFECYCLE keys.
    // Their sinks are the `--peer` and `--router-hat` run-modes, so a build
    // carrying NEITHER feature compiles no startup-phase host at all and both
    // flags exit(2) naming the build — the R311y844 rule. A build with either
    // one has a sink, which is why this is a disjunction and not two rows.
    // `connect/timeout_ms` left this list: the one-shot `--connect`
    // client runs a startup connect phase in every build, so no build lacks
    // its sink.
    // R2950 — the peer's start window: its only sink is the `--peer` run.
    if !cfg!(feature = "routing-peer") {
        out.push("scouting/delay");
        out.push("open/return_conditions/connect_scouted");
    }
    if !cfg!(any(feature = "routing-peer", feature = "router-hat-router")) {
        // Item 751 — the partition. The one-shot client carries it in every
        // build, but a file reaches it only where the reader reads the key, and
        // the reader's capability (`routing-router-hat`) is in a demo build
        // exactly when one of these two is; without it the key is refused by name.
        out.push("gateway/south");
        out.push("connect/exit_on_failure");
        out.push("listen/retry");
        out.push("listen/timeout_ms");
        out.push("listen/exit_on_failure");
    }
    // A key whose reader is a capability this build was made without: the reader refuses a
    // document that states it before any site here decides it, so it reaches nothing in this
    // binary, whichever site would have carried it in a build with the capability.
    for (key, _, built) in wz::runtime_tokio::zenoh_config::CAPABILITY_HONOURED_KEYS {
        if !*built && !out.contains(key) {
            out.push(*key);
        }
    }
    out
}

#[cfg(all(test, feature = "zenoh-config"))]
mod stock_config_tests {
    use super::*;

    use wz::runtime_tokio::zenoh_config::{
        CONFIG_KEYS_PROVEN_ON_THE_WIRE, HONOURED_CONFIG_KEYS, WZ_EXTENSION_HONOURED_KEYS,
    };

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| String::from(*s)).collect()
    }

    fn expand(cli: &[&str], file: &str) -> Result<StockConfigExpansion, String> {
        expand_stock_zenoh_config(&argv(cli), |_| Ok(String::from(file)))
            .map(|o| o.expect("--config was on the command line"))
    }

    /// The flag a `--config` run adds so the run-mode `run` hosts the admin
    /// space zenohd turns on over its file: `--config-queryable` on the mesh
    /// nodes, and on the single-session client where the build compiles its
    /// host. Stated here rather than read off `daemon_admin_host`, so the tests
    /// that use it judge that function instead of repeating it.
    fn daemon_admin_flags(run: Option<&str>) -> Vec<String> {
        let on_the_flag = matches!(run, Some("--peer") | Some("--client-node"))
            || (matches!(run, Some("--connect") | Some("--scout"))
                && cfg!(feature = "adminspace-core"));
        if on_the_flag {
            argv(&["--config-queryable"])
        } else {
            Vec::new()
        }
    }

    /// The honoured keys a `--config` run decides whatever the file says, as
    /// zenohd does after it loads its file: the table's rows written over the
    /// file.
    fn keys_the_daemon_form_decides() -> Vec<&'static str> {
        wz::runtime_tokio::zenoh_config::DAEMON_OVERRIDES
            .iter()
            .filter(|row| row.overrides_the_file())
            .map(|row| row.key)
            .collect()
    }

    /// `want`, the argv a document's run-mode and endpoints expand to, followed
    /// by `daemon_admin_flags` for the run-mode it starts with.
    fn with_daemon_admin(want: &[&str]) -> Vec<String> {
        let mut out = argv(want);
        out.extend(daemon_admin_flags(want.first().copied()));
        out
    }

    /// R2593 — a file's link socket buffers reach `--link-config`, one key per
    /// flag, and a key the operator typed for the same kind is theirs: the file
    /// neither overrides it nor is dropped for the keys the operator left
    /// alone. The expansion is read back through `TransportTuning`, the call
    /// `main` makes, so this judges what the node gets and not only the argv.
    ///
    /// A `tls/` link's buffers are read where the build has that link; a build
    /// without it refuses a file that states one by the key's name, and the
    /// `tcp/` half is then judged on a file that states only its own keys.
    #[test]
    fn link_socket_buffers_expand_per_key_and_yield_to_a_typed_key() {
        use wz::runtime_tokio::locator::Proto;
        const TLS_KEY: &str = "transport/link/tls/so_sndbuf";
        let tcp_only = r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                            transport: { link: { tcp: { so_rcvbuf: 4096, so_sndbuf: 8192 } } } }"#;
        let with_tls = r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                            transport: { link: { tcp: { so_rcvbuf: 4096, so_sndbuf: 8192 },
                                                 tls: { so_sndbuf: 16384 } } } }"#;

        let file = if wz::runtime_tokio::zenoh_config::config_key_in_build(TLS_KEY) {
            let alone = expand(&["--config", "z.json5"], with_tls).expect("a valid file");
            let tuning = TransportTuning::from_argv(&alone.argv).expect("parseable argv");
            assert_eq!(
                tuning.link_defaults.for_proto(Proto::Tls).so_sndbuf,
                Some(16384)
            );
            with_tls
        } else {
            let refused = expand(&["--config", "z.json5"], with_tls)
                .expect_err("a tls link's buffer is an instruction this build cannot carry out");
            assert!(
                refused.contains(TLS_KEY) && refused.contains("transport-link-tls"),
                "the refusal names the key and the capability: {refused}"
            );
            tcp_only
        };

        let alone = expand(&["--config", "z.json5"], file).expect("a valid file");
        let tuning = TransportTuning::from_argv(&alone.argv).expect("parseable argv");
        let tcp = tuning.link_defaults.for_proto(Proto::Tcp);
        assert_eq!((tcp.so_rcvbuf, tcp.so_sndbuf), (Some(4096), Some(8192)));

        let typed = expand(
            &["--config", "z.json5", "--link-config", "tcp#so_rcvbuf=2048"],
            file,
        )
        .expect("a valid file");
        let effect = |key: &str| {
            typed
                .effects
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, e)| *e)
                .unwrap_or_else(|| panic!("{key}: no decision recorded"))
        };
        assert_eq!(
            effect("transport/link/tcp/so_rcvbuf"),
            KeyEffect::OverriddenOnTheCommandLine
        );
        assert_eq!(effect("transport/link/tcp/so_sndbuf"), KeyEffect::Expanded);
        let tuning = TransportTuning::from_argv(&typed.argv).expect("parseable argv");
        let tcp = tuning.link_defaults.for_proto(Proto::Tcp);
        assert_eq!(
            (tcp.so_rcvbuf, tcp.so_sndbuf),
            (Some(2048), Some(8192)),
            "the typed key stands and the file's other key still arrives"
        );
    }

    /// The expiry teardown reaches the layers of all three certificate kinds
    /// from the one key, a kind the operator typed keeps its own value, and a
    /// named `false` adds nothing. Read back through `TransportTuning`, the
    /// call `main` makes, so this judges what the node's links get.
    #[test]
    fn the_expiry_flag_expands_onto_every_certificate_kind() {
        use wz::runtime_tokio::locator::{LinkTlsMaterial, Proto};
        let key = "transport/link/tls/close_link_on_expiration";
        let file = r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                        transport: { link: { tls: { close_link_on_expiration: true } } } }"#;
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
            let refused = expand(&["--config", "z.json5"], file)
                .expect_err("a build without tls or quic refuses the flag by its key");
            assert!(refused.contains(key), "{refused}");
            return;
        }
        let silent = LinkTlsMaterial::NONE;
        let effect = |exp: &StockConfigExpansion| {
            exp.effects
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, e)| *e)
                .unwrap_or_else(|| panic!("{key}: no decision recorded"))
        };

        let alone = expand(&["--config", "z.json5"], file).expect("a valid file");
        assert_eq!(effect(&alone), KeyEffect::Expanded);
        let tuning = TransportTuning::from_argv(&alone.argv).expect("parseable argv");
        for proto in [Proto::Tls, Proto::Quic, Proto::QuicDatagram] {
            assert!(
                tuning.link_defaults.closes_on_expiration(proto, &silent),
                "{proto:?}"
            );
        }
        assert!(!tuning
            .link_defaults
            .closes_on_expiration(Proto::Tcp, &silent));

        let typed = expand(
            &[
                "--config",
                "z.json5",
                "--link-config",
                "quic#close_link_on_expiration=false",
            ],
            file,
        )
        .expect("a valid file");
        assert_eq!(effect(&typed), KeyEffect::Expanded);
        let tuning = TransportTuning::from_argv(&typed.argv).expect("parseable argv");
        assert!(!tuning
            .link_defaults
            .closes_on_expiration(Proto::Quic, &silent));
        assert!(tuning
            .link_defaults
            .closes_on_expiration(Proto::Tls, &silent));

        let off = expand(
            &["--config", "z.json5"],
            r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                 transport: { link: { tls: { close_link_on_expiration: false } } } }"#,
        )
        .expect("a valid file");
        assert_eq!(effect(&off), KeyEffect::AlreadyTheBehaviour);
        assert!(!off.argv.iter().any(|a| a == "--link-config"));
    }

    /// [`expand`] as a build that carries EVERY link zenoh does.
    ///
    /// R2070 (open-debt item 487) — the key-coverage fixtures state the TLS
    /// root-CA case over a `tls/...` endpoint (that flag's precondition is an
    /// endpoint of that scheme), and on a default build the reader now refuses
    /// such a file before reading a key. That refusal is right, and it is
    /// witnessed by `a_scheme_this_build_has_no_backend_for_is_refused_up_front`;
    /// what it must not do is answer a question about key→flag mapping with a
    /// fact about cargo features. So the coverage test names its reader, and
    /// every other test here keeps using [`expand`] — the shipped path, census
    /// and all.
    fn expand_as_a_build_with_every_link(
        cli: &[&str],
        file: &str,
    ) -> Result<StockConfigExpansion, String> {
        expand_stock_zenoh_config_for_build(
            &argv(cli),
            |_| Ok(String::from(file)),
            wz::runtime_tokio::zenoh_config::ZENOH_LINK_PROTOCOLS,
        )
        .map(|o| o.expect("--config was on the command line"))
    }

    /// A storage declared in the file's `plugins` section is only ever hosted by
    /// `--storage-host`, so a peer-mode document that declares one SELECTS that
    /// run-mode, with its one listen endpoint, and `plugins` goes onto it. The
    /// same file with no storage still comes up as `--peer`, and a typed role
    /// still wins over the file.
    #[test]
    fn a_peer_document_that_declares_a_storage_selects_the_storage_host() {
        let storages = r#"plugins: { storage_manager: { storages: { demo:
            { key_expr: "demo/**", volume: "memory" } } } }"#;
        let with = format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:7447"] }}, {storages} }}"#
        );
        let ex = expand(&["--config", "z.json5"], &with).expect("a valid file");
        assert_eq!(
            ex.added
                .iter()
                .take(2)
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["--storage-host", "tcp/127.0.0.1:7447"],
            "the host, and the file's own endpoint: {:?}",
            ex.added
        );
        assert!(
            !ex.added.iter().any(|a| a == "--peer"),
            "a peer run would host no storage: {:?}",
            ex.added
        );
        for key in ["mode", "listen/endpoints"] {
            assert_eq!(
                ex.effect(key),
                Some(KeyEffect::Expanded),
                "{key} reached the node: {:?}",
                ex.effects
            );
        }
        // The section rides on the host where this run HAS a host. The file selects the tokio
        // engine's `--storage-host`, and a build without that host
        // (`adminspace-config-hotreload`) still selects it (the file declared a storage, and a
        // peer would silently host none), and that binary then exits(2) naming the feature it
        // wants: the section is withheld from that run where the build hosts storages on the
        // cooperative engine alone, and has no sink where it hosts none.
        if cfg!(feature = "adminspace-config-hotreload") {
            assert!(
                ex.added.iter().any(|a| a == "--plugins"),
                "the section rides on the host: {:?}",
                ex.added
            );
            assert_eq!(ex.effect("plugins"), Some(KeyEffect::Expanded));
        } else if cfg!(feature = "engine-coop") {
            assert_eq!(
                ex.effect("plugins"),
                Some(KeyEffect::WithheldFromThisRun(
                    "a storage manager (this build runs one on --coop-engine --storage-host)"
                ))
            );
        } else {
            assert_eq!(ex.effect("plugins"), Some(KeyEffect::NoSinkInThisBuild));
        }

        let without = r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:7447"] } }"#;
        let ex = expand(&["--config", "z.json5"], without).expect("a valid file");
        assert_eq!(ex.added.first().map(String::as_str), Some("--peer"));

        let typed = expand(&["--config", "z.json5", "--peer", "tcp/127.0.0.1:1"], &with)
            .expect("a valid file");
        assert!(
            !typed.added.iter().any(|a| a == "--storage-host"),
            "a typed role is the operator's choice: {:?}",
            typed.added
        );
    }

    /// The storage host binds ONE endpoint. A document that declares storages
    /// and names several is REFUSED, in words that name the count; the same
    /// document without storages still binds all of them as a peer. Never cut to
    /// the first: that cut is the defect `listen/endpoints` once had.
    #[test]
    fn a_storage_document_naming_several_listen_endpoints_is_refused_not_cut() {
        let storages = r#"plugins: { storage_manager: { storages: { demo:
            { key_expr: "demo/**", volume: "memory" } } } }"#;
        let two = format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"] }},
               {storages} }}"#
        );
        let refusal = match expand(&["--config", "z.json5"], &two) {
            Ok(ex) => panic!(
                "two endpoints and a storage must be refused: {:?}",
                ex.added
            ),
            Err(refusal) => refusal,
        };
        assert!(
            refusal.contains("storage host binds one listen endpoint")
                && refusal.contains("names 2"),
            "{refusal}"
        );

        let no_storage = r#"{ mode: "peer", listen: { endpoints:
            ["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"] } }"#;
        let ex = expand(&["--config", "z.json5"], no_storage).expect("a valid file");
        assert_eq!(ex.added.first().map(String::as_str), Some("--peer"));
        assert_eq!(
            ex.added.get(1).map(String::as_str),
            Some("tcp/127.0.0.1:7447,tcp/127.0.0.1:7448")
        );
    }

    /// The host announces a peer and dials nothing. A router document with
    /// storages keeps its run-mode and has `plugins` reported withheld, in the
    /// words the consumer quotes; a peer document that also lists
    /// `connect/endpoints` has THAT key reported withheld in the host's own
    /// words.
    #[test]
    fn the_storage_host_reports_a_router_document_and_a_connect_list_as_withheld() {
        let storages = r#"plugins: { storage_manager: { storages: { demo:
            { key_expr: "demo/**", volume: "memory" } } } }"#;
        let router = format!(
            r#"{{ mode: "router", listen: {{ endpoints: ["tcp/127.0.0.1:7447"] }}, {storages} }}"#
        );
        let ex = expand(&["--config", "z.json5"], &router).expect("a valid file");
        // Without a host in the build the section has no sink at all, which is
        // the verdict that comes first; with one, the reason is the run-mode.
        let withheld = if cfg!(any(
            feature = "adminspace-config-hotreload",
            feature = "engine-coop"
        )) {
            KeyEffect::WithheldFromThisRun("a storage manager (only --storage-host runs one)")
        } else {
            KeyEffect::NoSinkInThisBuild
        };
        assert_eq!(ex.effect("plugins"), Some(withheld), "{:?}", ex.effects);
        assert!(
            !ex.added.iter().any(|a| a == "--storage-host"),
            "the host is a peer: {:?}",
            ex.added
        );

        let dialling = format!(
            r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:7447"] }},
               connect: {{ endpoints: ["tcp/127.0.0.1:7500"] }}, {storages} }}"#
        );
        let ex = expand(&["--config", "z.json5"], &dialling).expect("a valid file");
        assert_eq!(
            ex.effect("connect/endpoints"),
            Some(KeyEffect::WithheldFromThisRun(
                "the storage host dials nothing (it only accepts)"
            )),
            "{:?}",
            ex.effects
        );
        assert!(
            !ex.added.iter().any(|a| a == "--connect"),
            "no dial reaches the host: {:?}",
            ex.added
        );
    }

    /// §5.23 `adminspace-core` — a client document that enables the admin space
    /// hands the single-session client `--config-queryable`, its permits and its
    /// `metadata` in a build that hosts one, and the argv it hands over is one
    /// `main` accepts. In a build that hosts none every admin key is withheld by
    /// name and no admin flag reaches the argv, so a valid stock config never
    /// becomes a node that exits(2).
    #[test]
    fn a_client_document_enables_its_admin_space_where_the_build_hosts_one() {
        let doc = r#"{ mode: "client", connect: { endpoints: ["tcp/127.0.0.1:7447"] },
                       metadata: { name: "client-a" },
                       adminspace: { enabled: true, permissions: { read: true, write: true } } }"#;
        let ex = expand(&["--config", "z.json5"], doc).expect("a valid file");
        let carried = |flag: &str| ex.added.iter().any(|a| a == flag);
        assert!(carried("--connect"), "the client run: {:?}", ex.added);
        let admin_flags = [
            "--config-queryable",
            "--config-writable",
            "--config-write-permit",
            "--metadata",
        ];
        if cfg!(feature = "adminspace-core") {
            for flag in admin_flags {
                assert!(
                    carried(flag),
                    "{flag} must reach the client: {:?}",
                    ex.added
                );
            }
            for key in [
                "adminspace/enabled",
                "adminspace/permissions/write",
                "metadata",
            ] {
                assert!(
                    ex.effect(key).is_some_and(|e| e.reached_the_node()),
                    "{key}: {:?}",
                    ex.effects
                );
            }
            let spec = session_admin_spec(&ex.argv, "--connect", None, false)
                .expect("main accepts what the expansion hands over")
                .expect("and hosts the admin space");
            assert!(spec.read && spec.write, "{spec:?}");
        } else {
            for flag in admin_flags {
                assert!(!carried(flag), "{flag} reached a client that hosts none");
            }
            let withheld = KeyEffect::WithheldFromThisRun(
                single_session_admin_refusal("--connect", false).expect("this build hosts none"),
            );
            for key in [
                "adminspace/enabled",
                "adminspace/permissions/read",
                "adminspace/permissions/write",
            ] {
                assert_eq!(ex.effect(key), Some(withheld), "{key}: {:?}", ex.effects);
            }
        }
    }

    /// The one-shot acceptor hosts no admin space in any build, so a document
    /// enabling one beside a typed `--listen` has its admin keys withheld in the
    /// acceptor's own words rather than handed a flag `main` refuses.
    #[test]
    fn an_acceptor_run_has_the_admin_keys_withheld() {
        let doc = r#"{ mode: "peer", adminspace: { enabled: true } }"#;
        let ex = expand(&["--config", "z.json5", "--listen", "tcp/127.0.0.1:0"], doc)
            .expect("a valid file");
        assert!(
            !ex.added.iter().any(|a| a == "--config-queryable"),
            "{:?}",
            ex.added
        );
        assert_eq!(
            ex.effect("adminspace/enabled"),
            Some(KeyEffect::WithheldFromThisRun(
                single_session_admin_refusal("--listen", false).expect("the acceptor hosts none")
            )),
            "{:?}",
            ex.effects
        );
    }

    /// With `--coop-engine` an acceptor's admin keys reach the node: the
    /// cooperative run hosts the admin space on `--listen` too. Turned red by an
    /// expansion that does not read the engine.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn a_coop_acceptor_run_gains_the_admin_flag() {
        let doc = r#"{ mode: "peer", adminspace: { enabled: true } }"#;
        let ex = expand(
            &[
                "--config",
                "z.json5",
                "--listen",
                "tcp/127.0.0.1:0",
                "--coop-engine",
            ],
            doc,
        )
        .expect("a valid file");
        assert!(
            ex.added.iter().any(|a| a == "--config-queryable"),
            "{:?}",
            ex.added
        );
    }

    /// A `--config` run is the daemon form, and zenohd hosts the admin space in
    /// every mode whatever its file says about `adminspace/enabled`
    /// (`zenohd/src/main.rs` @ `config.adminspace.set_enabled(true).unwrap();`).
    /// Each run-mode is asked with no block, with `enabled: true` and with
    /// `enabled: false`: the mesh nodes, and the client where the build compiles
    /// its host, gain `--config-queryable` all three times; the router needs no
    /// flag; and the file's `false` is reported overridden, not applied.
    #[test]
    fn the_daemon_form_hosts_the_admin_space_in_every_mode_whatever_the_file_says() {
        let modes = [
            (
                r#"mode: "client", connect: { endpoints: ["tcp/r:7447"] }"#,
                "--connect",
            ),
            (
                r#"mode: "client", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                   connect: { endpoints: ["tcp/r:7447"] }"#,
                "--client-node",
            ),
            (
                r#"mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] }"#,
                "--peer",
            ),
            (
                r#"mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] }"#,
                "--router-hat",
            ),
        ];
        for (endpoints, run) in modes {
            let on_the_flag = !daemon_admin_flags(Some(run)).is_empty();
            let hosts = if run == "--router-hat" {
                cfg!(feature = "adminspace-router-linkstate")
            } else {
                on_the_flag
            };
            for (block, enabled) in [
                ("", None),
                (", adminspace: { enabled: true }", Some(true)),
                (", adminspace: { enabled: false }", Some(false)),
            ] {
                let doc = format!("{{ {endpoints}{block} }}");
                let ex = expand(&["--config", "z.json5"], &doc)
                    .unwrap_or_else(|e| panic!("{run}{block}: {e}"));
                assert_eq!(
                    ex.added.first().map(String::as_str),
                    Some(run),
                    "{block}: {:?}",
                    ex.added
                );
                let queryables = ex
                    .added
                    .iter()
                    .filter(|a| *a == "--config-queryable")
                    .count();
                assert_eq!(
                    queryables,
                    usize::from(on_the_flag),
                    "{run}{block}: {:?}",
                    ex.added
                );
                let effect = ex.effect("adminspace/enabled");
                match enabled {
                    None => assert_eq!(effect, None, "{run}: the key is not named"),
                    Some(_) if !hosts => assert!(
                        matches!(effect, Some(KeyEffect::WithheldFromThisRun(_))),
                        "{run}{block}: {effect:?}"
                    ),
                    Some(true) => {
                        assert_eq!(effect, Some(KeyEffect::AlreadyTheBehaviour), "{run}{block}")
                    }
                    Some(false) => {
                        assert_eq!(
                            effect,
                            Some(KeyEffect::OverriddenByTheDaemonForm),
                            "{run}{block}"
                        );
                        assert!(
                            !ex.applied().contains(&"adminspace/enabled"),
                            "{run}: the file's `false` did not reach the node"
                        );
                        assert!(
                            ex.read_but_not_applied_with_reasons()
                                .iter()
                                .any(|l| l.starts_with("adminspace/enabled (")
                                    && l.contains("as zenohd does")),
                            "{run}: {:?}",
                            ex.read_but_not_applied_with_reasons()
                        );
                    }
                }
            }
        }
    }

    /// zenohd keeps the permissions its file states when it turns the admin
    /// space on over `enabled: false`, so a disabled block still expands to the
    /// read and write flags it names.
    #[test]
    fn a_disabled_block_still_states_the_permissions_the_daemon_form_serves() {
        let doc = r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                       adminspace: { enabled: false,
                                     permissions: { read: false, write: true } } }"#;
        let ex = expand(&["--config", "z.json5"], doc).expect("a valid file");
        assert_eq!(
            ex.added,
            argv(&[
                "--peer",
                "tcp/127.0.0.1:0",
                "--config-queryable",
                "--no-admin-read",
                "--config-writable",
                "--config-write-permit",
            ])
        );
        assert_eq!(
            ex.effect("adminspace/enabled"),
            Some(KeyEffect::OverriddenByTheDaemonForm)
        );
        for key in [
            "adminspace/permissions/read",
            "adminspace/permissions/write",
        ] {
            assert_eq!(
                ex.effect(key),
                Some(KeyEffect::Expanded),
                "{key}: {:?}",
                ex.effects
            );
        }
    }

    /// A file's `plugins` section rides on the node of the `--coop-engine` storage host as
    /// `--plugins` in a build with the cooperative engine, whether or not it has the tokio
    /// engine's host: that node runs its plugins from the section. Turned red by a sink of the
    /// section read off the tokio engine's host alone.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn the_plugins_section_rides_on_the_coop_storage_host() {
        let ex = expand(
            &[
                "--config",
                "z.json5",
                "--coop-engine",
                "--storage-host",
                "tcp/127.0.0.1:0",
            ],
            r#"{ mode: "peer", plugins: { storage_manager: { storages: { demo:
                { key_expr: "demo/**", volume: "memory" } } } } }"#,
        )
        .expect("a valid file");
        assert_eq!(
            ex.effect("plugins"),
            Some(KeyEffect::Expanded),
            "{:?}",
            ex.effects
        );
        assert!(
            parse_pair(&ex.added, "--plugins").is_some_and(|s| s.contains("storage_manager")),
            "{:?}",
            ex.added
        );
        assert!(ex.applied().contains(&"plugins"), "{:?}", ex.applied());
    }

    /// zenohd turns plugin lookup by name on over its file, so the node of the `--coop-engine`
    /// storage host of a `--config` run gains `--cfg plugins_loading/enabled:true` with no key
    /// named, where the build loads the plugins of a library; a named `false` is reported
    /// overridden rather than applied, a named `true` is applied, a pair the operator typed for
    /// the key is kept, and the tokio storage host, which loads none, gains nothing.
    #[test]
    fn the_daemon_form_turns_plugin_loading_on_for_the_coop_storage_host() {
        const KEY: &str = "plugins_loading/enabled";
        let coop_host = [
            "--config",
            "z.json5",
            "--coop-engine",
            "--storage-host",
            "tcp/127.0.0.1:0",
        ];
        let loads = cfg!(all(
            feature = "plugin-dynamic-loading",
            feature = "engine-coop"
        ));
        let pairs = |ex: &StockConfigExpansion| parse_pairs(&ex.added, "--cfg");
        let on = vec![String::from("plugins_loading/enabled:true")];

        let silent = expand(&coop_host, r#"{ mode: "peer" }"#).expect("a valid file");
        assert_eq!(pairs(&silent), if loads { on.clone() } else { Vec::new() });
        assert_eq!(silent.effect(KEY), None, "the key is not named");

        let tokio_host = expand(
            &["--config", "z.json5", "--storage-host", "tcp/127.0.0.1:0"],
            r#"{ mode: "peer", plugins_loading: { enabled: true } }"#,
        );
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(KEY) {
            let refused = tokio_host.expect_err("a key whose reader the build lacks is refused");
            assert!(refused.contains(KEY), "{refused}");
            return;
        }
        let tokio_host = tokio_host.expect("a valid file");
        assert_eq!(pairs(&tokio_host), Vec::<String>::new());
        if !loads {
            return;
        }
        assert!(
            matches!(
                tokio_host.effect(KEY),
                Some(KeyEffect::WithheldFromThisRun(_))
            ),
            "{:?}",
            tokio_host.effects
        );

        let off = expand(
            &coop_host,
            r#"{ mode: "peer", plugins_loading: { enabled: false } }"#,
        )
        .expect("a valid file");
        assert_eq!(pairs(&off), on);
        assert_eq!(off.effect(KEY), Some(KeyEffect::OverriddenByTheDaemonForm));
        assert!(!off.applied().contains(&KEY), "{:?}", off.applied());
        let named_on = expand(
            &coop_host,
            r#"{ mode: "peer", plugins_loading: { enabled: true } }"#,
        )
        .expect("a valid file");
        assert_eq!(pairs(&named_on), on);
        assert_eq!(named_on.effect(KEY), Some(KeyEffect::Expanded));

        let mut typed = coop_host.to_vec();
        typed.extend(["--cfg", "/plugins_loading/enabled: true"]);
        let kept = expand(&typed, r#"{ mode: "peer" }"#).expect("a valid file");
        assert_eq!(pairs(&kept), Vec::<String>::new(), "{:?}", kept.added);
    }

    /// A file's `metadata` reaches the node of the `--coop-engine` storage host, in the form
    /// upstream's configuration holds it and its admin space serves it: keys sorted at every depth
    /// and numbers as `serde_json` writes them. Turned red by a sink list that counts the tokio
    /// engine's admin hosts alone, under which the key is named as one the build has no sink for
    /// and the node answers `null`.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn a_files_metadata_reaches_the_coop_storage_host() {
        let ex = expand(
            &[
                "--config",
                "z.json5",
                "--coop-engine",
                "--storage-host",
                "tcp/127.0.0.1:0",
            ],
            r#"{ mode: "peer", metadata: { zeta: 1, floor: 1.50,
                 nested: { b: [1e30, "tab\there"], a: null } } }"#,
        )
        .expect("a valid file");
        assert_eq!(
            ex.effect("metadata"),
            Some(KeyEffect::Expanded),
            "{:?}",
            ex.effects
        );
        let host = crate::coop_storage_host::CoopStorageHost {
            listen: String::from("127.0.0.1:0"),
            storage_dir: None,
            admin: SessionAdminSpec {
                read: true,
                write: false,
                metadata: metadata_flag(&ex.argv).expect("main accepts the value"),
            },
            plugins: None,
            cfg: Vec::new(),
            tuning: TransportTuning::default(),
            aggregation: false,
            uncarried: Vec::new(),
        };
        let held = host.config().expect("a configuration").get_json("metadata");
        assert_eq!(
            held.expect("the configuration holds the key"),
            r#"{"floor":1.5,"nested":{"a":null,"b":[1e+30,"tab\there"]},"zeta":1}"#
        );
    }

    /// The search dirs of a file reach the node of the `--coop-engine` storage host as zenohd's
    /// `--cfg`, and a pair the operator typed for the key with another list overrides them.
    #[test]
    fn the_search_dirs_reach_the_coop_storage_host_as_a_cfg_pair() {
        const KEY: &str = "plugins_loading/search_dirs";
        if !cfg!(all(
            feature = "plugin-dynamic-loading",
            feature = "engine-coop"
        )) {
            return;
        }
        let file = r#"{ mode: "peer", plugins_loading: { search_dirs: ["/opt/wz/plugins"] } }"#;
        let mut cli = vec![
            "--config",
            "z.json5",
            "--coop-engine",
            "--storage-host",
            "tcp/127.0.0.1:0",
        ];
        let ex = expand(&cli, file).expect("a valid file");
        assert_eq!(
            ex.effect(KEY),
            Some(KeyEffect::Expanded),
            "{:?}",
            ex.effects
        );
        let dirs: Vec<String> = parse_pairs(&ex.added, "--cfg")
            .into_iter()
            .filter(|pair| pair.starts_with("plugins_loading/search_dirs:"))
            .collect();
        assert_eq!(dirs.len(), 1, "{:?}", ex.added);
        assert!(dirs[0].contains("/opt/wz/plugins"), "{dirs:?}");

        cli.extend(["--cfg", r#"plugins_loading/search_dirs:["/srv"]"#]);
        let typed = expand(&cli, file).expect("a valid file");
        assert_eq!(
            typed.effect(KEY),
            Some(KeyEffect::OverriddenOnTheCommandLine),
            "{:?}",
            typed.effects
        );
    }

    /// The flag is added once, never beside a typed one; the one-shot acceptor,
    /// the storage host and a document that selects no run-mode gain none, the
    /// last with its `enabled` told why.
    #[test]
    fn the_daemon_admin_flag_is_added_once_and_only_where_a_run_mode_hosts_on_it() {
        let peer = r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] } }"#;
        let typed =
            expand(&["--config", "z.json5", "--config-queryable"], peer).expect("a valid file");
        assert_eq!(typed.added, argv(&["--peer", "tcp/127.0.0.1:0"]));

        let acceptor = expand(
            &["--config", "z.json5", "--listen", "tcp/127.0.0.1:0"],
            peer,
        )
        .expect("a valid file");
        assert!(acceptor.added.is_empty(), "{:?}", acceptor.added);

        let storage = r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:7447"] },
                           plugins: { storage_manager: { storages: { demo:
                             { key_expr: "demo/**", volume: "memory" } } } } }"#;
        let host = expand(&["--config", "z.json5"], storage).expect("a valid file");
        assert_eq!(
            host.added.first().map(String::as_str),
            Some("--storage-host")
        );
        assert!(
            !host.added.iter().any(|a| a == "--config-queryable"),
            "{:?}",
            host.added
        );

        let unselected = expand(
            &["--config", "z.json5"],
            r#"{ mode: "peer", listen: { endpoints: [] }, adminspace: { enabled: true } }"#,
        )
        .expect("a valid file");
        assert!(unselected.added.is_empty(), "{:?}", unselected.added);
        assert_eq!(
            unselected.effect("adminspace/enabled"),
            Some(KeyEffect::WithheldFromThisRun(
                "an adminspace host (this document selects no run-mode)"
            ))
        );
    }

    /// How each run-mode hosts the daemon form's admin space, including the
    /// ones that refuse it by build or by run-mode.
    #[test]
    fn each_run_mode_states_how_it_hosts_the_daemon_admin_space() {
        assert_eq!(
            daemon_admin_host(Some("--peer"), false),
            DaemonAdminHost::OnTheFlag
        );
        assert_eq!(
            daemon_admin_host(Some("--client-node"), false),
            DaemonAdminHost::OnTheFlag
        );
        assert_eq!(
            daemon_admin_host(Some("--storage-host"), false),
            DaemonAdminHost::Always
        );
        assert_eq!(
            daemon_admin_host(Some("--listen"), false),
            DaemonAdminHost::Nowhere(
                single_session_admin_refusal("--listen", false).expect("the acceptor hosts none")
            )
        );
        for flag in ["--connect", "--scout"] {
            let want = if cfg!(feature = "adminspace-core") {
                DaemonAdminHost::OnTheFlag
            } else {
                DaemonAdminHost::Nowhere(
                    single_session_admin_refusal(flag, false).expect("this build hosts none"),
                )
            };
            assert_eq!(daemon_admin_host(Some(flag), false), want, "{flag}");
        }
        for flag in ["--listen", "--connect", "--scout"] {
            assert_eq!(
                daemon_admin_host(Some(flag), true),
                DaemonAdminHost::OnTheFlag,
                "{flag} on the cooperative engine"
            );
        }
        let router = daemon_admin_host(Some("--router-hat"), false);
        if cfg!(feature = "adminspace-router-linkstate") {
            assert_eq!(router, DaemonAdminHost::Always);
        } else {
            assert!(
                matches!(router, DaemonAdminHost::Nowhere(m) if m.contains("adminspace-router-linkstate")),
                "{router:?}"
            );
        }
        assert!(matches!(
            daemon_admin_host(None, false),
            DaemonAdminHost::Nowhere(_)
        ));
        // A configuration that enables no admin space has none to host in any
        // run-mode; one that enables it is hosted as the run-mode hosts it.
        for run in [
            Some("--peer"),
            Some("--storage-host"),
            Some("--router-hat"),
            None,
        ] {
            assert!(
                matches!(admin_host_of(false, run, false), DaemonAdminHost::Nowhere(m) if m.contains("enables none")),
                "{run:?}"
            );
            assert_eq!(
                admin_host_of(true, run, false),
                daemon_admin_host(run, false),
                "{run:?}"
            );
        }
    }

    #[test]
    fn no_config_flag_leaves_the_command_line_untouched() {
        let out = expand_stock_zenoh_config(&argv(&["--listen", "127.0.0.1:1"]), |_| {
            panic!("must not read a file")
        })
        .unwrap();
        assert!(out.is_none());
    }

    /// The four topology cases, each stated as the argv an operator would
    /// otherwise have typed.
    ///
    /// R2091 (open-debt item 508) — the router row moved from `--router` to
    /// `--router-hat`, and the fifth row below is what that move is FOR: a
    /// federating router carries its peer routers in `connect`, and
    /// `run_router_hat` reads that set off `--connect` exactly as the peer arm
    /// does. `--router` had no such parse, so those endpoints used to be
    /// dropped on the floor.
    ///
    /// Each row is followed by the flag its run-mode hosts the admin space on
    /// (`with_daemon_admin`), which a `--config` run adds whatever the file says.
    #[test]
    fn each_topology_the_config_can_describe_becomes_the_argv_for_it() {
        for (file, want) in [
            (
                r#"{ mode: "router", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
                vec!["--router-hat", "tcp/0.0.0.0:7447"],
            ),
            (
                r#"{ mode: "router",
                     listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     connect: { endpoints: ["tcp/r2:7447", "tcp/r3:7447"] } }"#,
                vec![
                    "--router-hat",
                    "tcp/0.0.0.0:7447",
                    "--connect",
                    "tcp/r2:7447,tcp/r3:7447",
                ],
            ),
            (
                r#"{ mode: "peer",
                     listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     connect: { endpoints: ["tcp/a:7447", "tcp/b:7447"] } }"#,
                vec![
                    "--peer",
                    "tcp/0.0.0.0:7447",
                    "--connect",
                    "tcp/a:7447,tcp/b:7447",
                ],
            ),
            // R2091b (open-debt item 511) — a peer with NO connect list is still
            // a peer. It used to be the one-shot acceptor, which answers no
            // Scouts and leaves after a round-trip.
            (
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
                vec!["--peer", "tcp/0.0.0.0:7447"],
            ),
            // R2091b — and a node that names no listen binds what a stock node
            // binds. Both values are upstream's own
            // (`DEFAULT_CONFIG.json5` `endpoints: { router: [..], peer: [..] }`),
            // and both were measured against a real zenohd: it answers on 7447
            // as a router and on an ephemeral port as a peer.
            (
                r#"{ mode: "router", connect: { endpoints: ["tcp/r2:7447"] } }"#,
                vec!["--router-hat", "tcp/[::]:7447", "--connect", "tcp/r2:7447"],
            ),
            (
                r#"{ mode: "peer", connect: { endpoints: ["tcp/r2:7447"] } }"#,
                vec!["--peer", "tcp/[::]:0", "--connect", "tcp/r2:7447"],
            ),
            // R2091b — a NAMED empty list suppresses that default, which is
            // upstream's behaviour too (measured: a zenohd handed an empty list
            // starts and names no locator). wz has no run-mode that binds
            // nothing, so it selects none rather than inventing an address the
            // document refused.
            (r#"{ mode: "peer", listen: { endpoints: [] } }"#, vec![]),
            // A client that names a listen endpoint and nothing to dial runs no
            // node here: upstream's would scout for its router first, and this
            // expansion emits no scouting run.
            (
                r#"{ mode: "client", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
                vec![],
            ),
            // With a router to dial it is the client node, binding and dialling
            // as upstream's client does (`fn start_client`).
            (
                r#"{ mode: "client", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     connect: { endpoints: ["tcp/router:7447"] } }"#,
                vec![
                    "--client-node",
                    "tcp/0.0.0.0:7447",
                    "--connect",
                    "tcp/router:7447",
                ],
            ),
            (
                r#"{ mode: "client", connect: { endpoints: ["tcp/router:7447"] } }"#,
                vec!["--connect", "tcp/router:7447"],
            ),
        ] {
            let out = expand(&["--config", "z.json5"], file).unwrap();
            assert_eq!(out.added, with_daemon_admin(&want), "{file}");
            // The expansion APPENDS; it never rewrites what was already there.
            assert_eq!(&out.argv[..2], &argv(&["--config", "z.json5"])[..]);
        }
    }

    /// R2099 (open-debt item 512) — an endpoint LIST reaches the command line
    /// whole, in both keys and in every run-mode that reads them.
    ///
    /// This is the unit half of item 512. Until this round the binding arm took
    /// `listen.first()` and the CLIENT arm took `connect[0]`, so a document
    /// naming two addresses produced a node that used one of them — while the
    /// report called the key APPLIED. Each row states BOTH counts through the
    /// argv it expects, so a regression to `.first()` fails on the value and not
    /// on some downstream symptom.
    #[test]
    fn an_endpoint_list_reaches_the_command_line_whole() {
        for (file, want) in [
            // The register's own measurement of item 512, verbatim.
            (
                r#"{ mode: "router",
                     listen: { endpoints: ["tcp/127.0.0.1:0", "tcp/127.0.0.2:0"] } }"#,
                vec!["--router-hat", "tcp/127.0.0.1:0,tcp/127.0.0.2:0"],
            ),
            // The peer host is a DIFFERENT run-mode host with its own bind, so
            // it is asked separately rather than assumed to follow.
            (
                r#"{ mode: "peer",
                     listen: { endpoints: ["tcp/127.0.0.1:0", "tcp/127.0.0.2:0"] } }"#,
                vec!["--peer", "tcp/127.0.0.1:0,tcp/127.0.0.2:0"],
            ),
            // Both lists at once: a binding mode carries its whole listen list
            // AND its whole connect list, which is the row that would catch a
            // fix applied to one key and not the other.
            (
                r#"{ mode: "peer",
                     listen: { endpoints: ["tcp/127.0.0.1:0", "tcp/127.0.0.2:0"] },
                     connect: { endpoints: ["tcp/a:7447", "tcp/b:7447"] } }"#,
                vec![
                    "--peer",
                    "tcp/127.0.0.1:0,tcp/127.0.0.2:0",
                    "--connect",
                    "tcp/a:7447,tcp/b:7447",
                ],
            ),
            // The same-seam residue item 512 named: the CLIENT arm, which used
            // to emit `connect[0]` while `--peer` joined the whole list.
            // Upstream's client walks the list too — `connect_peers_single_link`
            // returns on the first endpoint that OPENS, not on the first named.
            (
                r#"{ mode: "client",
                     connect: { endpoints: ["tcp/r1:7447", "tcp/r2:7447"] } }"#,
                vec!["--connect", "tcp/r1:7447,tcp/r2:7447"],
            ),
        ] {
            let out = expand(&["--config", "z.json5"], file).unwrap();
            assert_eq!(out.added, with_daemon_admin(&want), "{file}");
        }
    }

    /// R2099 (open-debt item 512) — the verdict for a LIST-valued key is a
    /// FUNCTION of what the expansion carried, and a partial carry is NOT
    /// applied.
    ///
    /// [`KeyEffect::PartlyExpanded`] has population zero in every expansion this
    /// binary produces, which is exactly why its witness drives
    /// [`list_key_effect`] directly: a guard whose only test is "no expansion
    /// reaches it" is a guard nobody has ever seen work. The counts item 512
    /// actually measured — two named, one carried — are the row that matters.
    #[test]
    fn a_list_key_is_applied_only_when_every_member_of_it_was_carried() {
        assert_eq!(list_key_effect(2, 2), KeyEffect::Expanded);
        assert!(list_key_effect(2, 2).reached_the_node());
        assert_eq!(list_key_effect(1, 1), KeyEffect::Expanded);

        let partial = list_key_effect(2, 1);
        assert_eq!(
            partial,
            KeyEffect::PartlyExpanded {
                named: 2,
                carried: 1
            }
        );
        assert!(
            !partial.reached_the_node(),
            "a key whose list was truncated is not applied"
        );
        // The operator is told the numbers, not just that something is wrong:
        // "some of your endpoints" is a puzzle, "1 of its 2" is a fact.
        assert_eq!(
            partial.why_not(),
            "only 1 of its 2 endpoints reach this run-mode"
        );
        // And the direction that means "the flag carried nothing at all" is not
        // silently folded into success either.
        assert!(!list_key_effect(2, 0).reached_the_node());
    }

    /// A topology named on the command line wins — the file supplies defaults,
    /// it does not overrule the operator standing in front of the machine. What
    /// the file adds beside a typed role is only what the daemon form adds for
    /// that role (`daemon_admin_flags`), never a role of its own.
    #[test]
    fn a_role_on_the_command_line_is_not_second_guessed_by_the_file() {
        for role in [
            vec!["--listen", "127.0.0.1:1"],
            vec!["--connect", "127.0.0.1:1"],
            // (No `--router` row since R2886: `main` rewrites it to `--router-hat`
            // before this expansion runs, so the row below is its case.)
            // R2091 (open-debt item 508) — `--router-hat` is in the set BECAUSE
            // the role expansion now emits it. Without this row a typed
            // `--router-hat` plus the `mode: "router"` file below would append a
            // second one, and the operator's command line would carry the same
            // run-mode flag twice with two different addresses.
            vec!["--router-hat", "127.0.0.1:1"],
            vec!["--peer", "127.0.0.1:1"],
            vec!["--storage-host", "127.0.0.1:1"],
            vec!["--scout"],
        ] {
            let mut cli = vec!["--config", "z.json5"];
            cli.extend(role.iter().copied());
            let out = expand(
                &cli,
                r#"{ mode: "router", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
            )
            .unwrap();
            assert_eq!(
                out.added,
                daemon_admin_flags(role.first().copied()),
                "{role:?}"
            );
        }
    }

    /// Only what the document SAID is applied. `qos` resolves to zenoh's `true`
    /// for a file that never mentions it, and adding `--qos` on the strength of
    /// that would change the transport the operator asked for.
    #[test]
    fn a_defaulted_value_is_not_an_instruction_but_a_named_one_is() {
        let silent = expand(
            &["--config", "z.json5"],
            r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] } }"#,
        )
        .unwrap();
        assert!(
            !silent.added.iter().any(|a| a == "--qos"),
            "{:?}",
            silent.added
        );
        assert!(!silent.added.iter().any(|a| a == "--max-links"));

        let explicit = expand(
            &["--config", "z.json5"],
            r#"{ mode: "client",
                 connect: { endpoints: ["tcp/r:7447"] },
                 transport: { unicast: { qos: { enabled: true },
                                         lowlatency: false,
                                         max_links: 4 } } }"#,
        )
        .unwrap();
        assert!(
            explicit.added.iter().any(|a| a == "--qos"),
            "{:?}",
            explicit.added
        );
        assert_eq!(
            explicit
                .added
                .iter()
                .position(|a| a == "--max-links")
                .map(|i| explicit.added[i + 1].clone()),
            Some(String::from("4"))
        );
        // Named but FALSE is still not an instruction to turn it on.
        assert!(!explicit.added.iter().any(|a| a == "--lowlatency"));
    }

    /// A transport flag the command line already set is left alone, the same
    /// rule the role flags follow.
    #[test]
    fn a_transport_flag_on_the_command_line_is_not_duplicated() {
        let out = expand(
            &["--config", "z.json5", "--max-links", "9", "--qos"],
            r#"{ mode: "client",
                 connect: { endpoints: ["tcp/r:7447"] },
                 transport: { unicast: { qos: { enabled: true }, max_links: 4 } } }"#,
        )
        .unwrap();
        // The ROLE still expands — no role flag was given — so the claim here
        // is about the transport pair only, and stating it that way is what
        // keeps this test from passing for the wrong reason.
        assert_eq!(out.added, with_daemon_admin(&["--connect", "tcp/r:7447"]));
    }

    /// A config that cannot work is refused BEFORE anything is started, which
    /// is the difference between a message and a node that is silently alone.
    #[test]
    fn a_topology_that_cannot_work_is_refused_up_front() {
        let err = expand(
            &["--config", "z.json5"],
            r#"{ mode: "peer", scouting: { multicast: { enabled: false } } }"#,
        )
        .unwrap_err();
        assert!(err.contains("cannot work"), "{err}");
        assert!(err.contains("nothing to connect to"), "{err}");

        let bad = expand(&["--config", "z.json5"], "{ mode: ").unwrap_err();
        assert!(bad.contains("not a JSON5 document"), "{bad}");

        let unreadable = expand_stock_zenoh_config(&argv(&["--config", "gone.json5"]), |p| {
            Err(format!("--config: cannot read {p}: no such file"))
        })
        .unwrap_err();
        assert!(unreadable.contains("gone.json5"), "{unreadable}");
    }

    /// R2070 (open-debt item 487) — a config that is correct FOR A STOCK
    /// ZENOHD and wrong for this binary. The scheme is a real zenoh one, so
    /// nothing about the file is malformed; what is missing is the link
    /// backend in the reader, and before this round the demo said nothing and
    /// failed at bind instead.
    ///
    /// The case is stated over a scheme that is NOT a default feature and is
    /// picked from the census at run time, so the test cannot go stale by
    /// asserting a gap that a later round closes: on a build that HAS every
    /// backend there is nothing to refuse, and the test says so rather than
    /// inventing a failure.
    #[test]
    fn a_scheme_this_build_has_no_backend_for_is_refused_up_front() {
        let census = wz::runtime_tokio::compiled_in_link_schemes();
        let Some(absent) = [
            "vsock",
            "serial",
            "unixpipe",
            "unixsock-stream",
            "ws",
            "tls",
        ]
        .into_iter()
        .find(|s| !census.contains(s)) else {
            // Every candidate is compiled in — there is no defect to produce,
            // and asserting one would be asserting the build's feature set.
            return;
        };
        let file =
            format!(r#"{{ mode: "client", connect: {{ endpoints: ["{absent}/host:7447"] }} }}"#);
        let err = expand(&["--config", "z.json5"], &file).unwrap_err();
        assert!(err.contains("cannot work"), "{err}");
        assert!(
            err.contains("this build has no link backend for"),
            "{absent} was not named as absent: {err}"
        );
        // CONTROL: the same file over a scheme the census DOES carry expands
        // instead of refusing, so the refusal is about the backend and not
        // about connect endpoints in general.
        let carried = census.first().expect("a build that can open something");
        let file =
            format!(r#"{{ mode: "client", connect: {{ endpoints: ["{carried}/host:7447"] }} }}"#);
        let out = expand(&["--config", "z.json5"], &file).expect("a carried scheme expands");
        assert_eq!(
            out.added,
            with_daemon_admin(&["--connect", &format!("{carried}/host:7447")])
        );
    }

    /// The keys wz does not honour reach the caller so they can be printed —
    /// the operator has to be able to see what their file did NOT do.
    ///
    /// R311y844 replaced this document's two examples. They were the TLS root
    /// CA and `queries_default_timeout`, and both are honoured now — which is
    /// that round in one sentence: the unhonoured list had been carrying keys
    /// wz could act on and simply had not been told about, alongside the ones
    /// it genuinely cannot. `plugins` and `transport/link/tx/threads` are the
    /// second kind (a plugin host; a TX thread pool wz does not have), so they
    /// are what this test is about now.
    #[test]
    fn the_keys_wz_does_not_honour_are_carried_out_to_be_reported() {
        // R2788 — `plugins: {}` became a NAMED key when the reader started
        // carrying the section, so the fixture now names a plugin wz does not
        // run: the section is named, and its member's leaf is still carried out
        // to be reported.
        let out = expand(
            &["--config", "z.json5"],
            r#"{ mode: "client",
                 connect: { endpoints: ["tcp/r:7447"] },
                 transport: { link: { tx: { threads: 8 } } },
                 plugins: { rest: { http_port: 8000 } } }"#,
        )
        .unwrap();
        assert_eq!(
            out.ignored,
            vec!["plugins/rest/http_port", "transport/link/tx/threads"]
        );
        assert_eq!(out.named, vec!["mode", "connect/endpoints", "plugins"]);
    }

    /// R2124 (open-debt item 504) — EVERY AXIS THE READER HANDS OVER REACHES A
    /// REPORT LINE, OR SAYS WHY IT IS NOT ONE.
    ///
    /// # What was unbound
    ///
    /// `ZenohConfigIngest` grew a third partition (item 500), per-key verdicts
    /// (item 508) and a fourth answer about silence (item 514). Each reached an
    /// operator because a person added an `eprintln!` to `main`, and nothing
    /// would have noticed if they had not. MEASURED on the tree before this
    /// round: deleting the READ line left 41 tests green. The only thing that
    /// ever objected was `dead_code`, and only when the deleted line happened
    /// to be a field's LAST reader — which the READ line was not.
    ///
    /// # The two halves, and why neither alone is enough
    ///
    /// The DESTRUCTURE makes the population the struct rather than a list: a
    /// field added to `StockConfigExpansion` fails to compile here until
    /// someone puts it in one of the two classes below. That is item 400's
    /// prescription -- a hand list is wrong on the day it is written.
    ///
    /// The CONTENT CHECK is what stops the classification from being a label
    /// nobody honours: for a fixture where every axis has something in it,
    /// each REPORTING field's own value must appear in the rendered lines. A
    /// field classified as reported and then dropped from `report_lines` fails
    /// here even though the destructure is satisfied.
    #[test]
    fn every_axis_the_reader_hands_over_reaches_a_line() {
        // A file that lights up every axis at once: honoured keys that reach a
        // flag and ones that do not, an unhonoured key, a key stated only for
        // other modes, and no `mode` at all so the silence axis fires too.
        // The `zext` member chooses a policy at the build's own value, which every
        // build's domain allows, so the policies axis has a line in every build.
        let overload = wz::runtime_tokio::policy::SessionPolicy::defaults()
            .subscriber_overload()
            .id();
        let out = expand(
            &["--config", "z.json5"],
            // No `mode`, so the silence axis fires and this node reads as
            // `router`, as zenohd reads it; `timestamping/enabled` then names a
            // row for PEER only, which is the axis that is neither
            // honoured-here nor unreadable.
            &format!(
                r#"{{ connect: {{ endpoints: ["tcp/r:7447"] }},
                     timestamping: {{ enabled: {{ peer: true }} }},
                     transport: {{ link: {{ tx: {{ threads: 8 }} }} }},
                     plugins: {{}},
                     zext: {{ policies: {{ "subscriber-overload": "{overload}" }} }} }}"#
            ),
        )
        .unwrap();

        // Each REPORTING field, with a string drawn from ITS OWN value that
        // must survive into the rendered report. Drawn from the value rather
        // than written here, so the witness cannot drift from what the fixture
        // actually produced.
        #[allow(clippy::type_complexity)]
        let reporting: &[(&str, &str, fn(&StockConfigExpansion) -> Option<String>)] = &[
            ("named", "READ", |e| {
                e.named.first().map(|k| (*k).to_string())
            }),
            ("effects", "APPLIED", |e| {
                e.effects.first().map(|(k, _)| (*k).to_string())
            }),
            ("ignored", "IGNORED", |e| e.ignored.first().cloned()),
            ("stated_for_other_modes", "STATED FOR OTHER MODES", |e| {
                e.stated_for_other_modes.first().map(|k| (*k).to_string())
            }),
            ("mode_unstated", "MODE UNSTATED", |e| {
                e.mode_unstated.as_ref().map(|u| u.to_string())
            }),
            ("added", "argv +=", |e| e.added.first().cloned()),
            ("mode", "STATED FOR OTHER MODES", |e| {
                Some(e.mode.to_str().to_string())
            }),
            ("policies", "POLICIES", |e| {
                e.chosen_policies().first().cloned()
            }),
        ];

        // NOT report axes, each with the reason it is not one. A field here is
        // a deliberate answer, which is the whole difference between this and
        // silence.
        let not_reported: &[(&str, &str)] = &[
            ("path", "the subject of every line, printed by the caller"),
            (
                "argv",
                "the OUTPUT of the expansion, not a statement about it",
            ),
        ];

        let lines = out.report_lines();
        assert!(
            !lines.is_empty(),
            "the fixture produced no report at all, so nothing below is measuring anything"
        );
        let rendered: String = lines
            .iter()
            .map(|(label, body)| format!("{label} {body}\n"))
            .collect();

        let mut missing: Vec<String> = Vec::new();
        for (field, label, witness) in reporting {
            let Some(w) = witness(&out) else {
                missing.push(format!(
                    "{field} is classified as reported and the fixture left it \
                     empty, so this test cannot tell whether it reaches a line"
                ));
                continue;
            };
            // The line with THIS label, not the report as a whole. See the
            // doc: `applied()` is derived from `named`, so a check that any
            // line may satisfy let the READ line be deleted in silence.
            let bodies: Vec<&str> = lines
                .iter()
                .filter(|(l, _)| l == label)
                .map(|(_, body)| body.as_str())
                .collect();
            if bodies.is_empty() {
                missing.push(format!(
                    "{field} is reported under {label:?} and the report has no \
                     such line at all; the reader knows something the operator \
                     is never told"
                ));
            } else if !bodies.iter().any(|body| body.contains(&w)) {
                missing.push(format!(
                    "{field} carries {w:?} and the {label:?} line(s) {bodies:?} \
                     do not; the axis is labelled and empty of its own value"
                ));
            }
        }
        assert!(
            missing.is_empty(),
            "{missing:#?}\n--- report ---\n{rendered}"
        );
        assert!(
            !not_reported.is_empty(),
            "the non-reporting class is empty; if that became true the \
             destructure below is the only thing left holding the population"
        );

        // The destructure. A field added to `StockConfigExpansion` does not
        // compile until it is listed above as one or the other.
        let StockConfigExpansion {
            path: _,
            argv: _,
            added: _,
            effects: _,
            named: _,
            ignored: _,
            stated_for_other_modes: _,
            mode: _,
            mode_unstated: _,
            policies: _,
        } = out;
    }

    /// The file's `zext` member is the node's snapshot, each chosen value reported with its layer;
    /// a file without it leaves zenoh's own values and prints no policies line, and a member the
    /// reader refuses fails the expansion naming the refusal, so the node never starts on it.
    #[test]
    fn the_wz_member_of_the_file_is_the_node_policies_and_a_refused_one_fails_the_run() {
        let defaults = super::resolve_policy();
        let silent = expand(
            &["--config", "z.json5"],
            r#"{ connect: { endpoints: ["tcp/r:7447"] } }"#,
        )
        .unwrap();
        assert_eq!(silent.policies.policy, defaults);
        assert!(silent.chosen_policies().is_empty());
        assert!(
            !silent
                .report_lines()
                .iter()
                .any(|(label, _)| *label == "POLICIES"),
            "a file that chooses no policy prints no policies line"
        );

        let overload = defaults.subscriber_overload().id();
        let chosen = expand(
            &["--config", "z.json5"],
            &format!(
                r#"{{ connect: {{ endpoints: ["tcp/r:7447"] }},
                     zext: {{ policies: {{ "subscriber-overload": "{overload}" }} }} }}"#
            ),
        )
        .unwrap();
        assert_eq!(
            chosen.chosen_policies(),
            [format!("subscriber-overload = {overload} (the document)")]
        );

        let refused = expand(
            &["--config", "z.json5"],
            r#"{ connect: { endpoints: ["tcp/r:7447"] },
                 zext: { policies: { "key-set": "ajar" } } }"#,
        )
        .unwrap_err();
        assert!(
            refused.starts_with("--config: z.json5: the `zext` member is refused: "),
            "{refused}"
        );
        assert!(refused.contains("`key-set` = `ajar`"), "{refused}");
    }

    /// The file's `zext` member states the node's runtime limits too, and the tuning `main` reads
    /// hands them to the machines the node makes for itself; a file that states none, and a node
    /// no file describes, run under the build defaults.
    #[test]
    fn the_wz_member_of_the_file_states_the_node_runtime_limits_the_tuning_hands_on() {
        use wz::runtime_tokio::limits::RuntimeLimits;
        assert_eq!(
            TransportTuning::default().runtime_limits,
            RuntimeLimits::defaults()
        );
        let silent = expand(
            &["--config", "z.json5"],
            r#"{ connect: { endpoints: ["tcp/r:7447"] } }"#,
        )
        .unwrap();
        assert_eq!(silent.policies.limits.runtime, RuntimeLimits::defaults());

        let mut stated = RuntimeLimits::defaults();
        let value = if stated.snapshot_period_ms() == 250 {
            125
        } else {
            250
        };
        if stated.select_snapshot_period_ms(value).is_err() {
            // A build that keeps the build's value alone refuses the statement; the reader's own
            // tests hold it to that.
            return;
        }
        let chosen = expand(
            &["--config", "z.json5"],
            &format!(
                r#"{{ connect: {{ endpoints: ["tcp/r:7447"] }},
                     zext: {{ limits: {{ SNAPSHOT_PERIOD_MS: {value} }} }} }}"#
            ),
        )
        .unwrap();
        assert_eq!(chosen.policies.limits.runtime, stated);
        let tuning = TransportTuning::from_argv(&chosen.argv)
            .expect("the expansion is parseable")
            .with_runtime_limits(chosen.policies.limits.runtime);
        assert_eq!(tuning.runtime_limits.snapshot_period_ms(), value);
    }

    /// The runtime limits a file's `zext/limits` states reach the node: the expansion carries them,
    /// the tuning `main` reads under them holds them for every dial, and a connect list longer
    /// than a stated `MAX_STATIC_CONNECT` is refused by the limit's name.
    #[test]
    fn the_runtime_limits_a_file_states_reach_the_tuning() {
        use wz::runtime_tokio::limits::RuntimeLimits;
        let stated = expand(
            &["--config", "z.json5"],
            r#"{ connect: { endpoints: ["tcp/r:7447"] },
                 zext: { limits: { MAX_LOCATOR_LEN: 32, MAX_STATIC_CONNECT: 1 } } }"#,
        );
        let stated = match stated {
            Ok(stated) => stated,
            // A build that keeps each limit at the build's value refuses the statement itself.
            Err(refused) => {
                assert!(
                    refused.starts_with("--config: z.json5: the `zext` member is refused: "),
                    "{refused}"
                );
                return;
            }
        };
        let runtime = stated.policies.limits.runtime;
        assert_ne!(runtime, RuntimeLimits::defaults());
        let tuning = TransportTuning::from_argv_under(
            &stated.argv,
            stated.policies.policy,
            &stated.policies.limits.session,
        )
        .expect("the expansion's flags parse")
        .with_runtime_limits(runtime);
        assert_eq!(tuning.runtime_limits, runtime);

        let refused = expand(
            &["--config", "z.json5"],
            r#"{ connect: { endpoints: ["tcp/r:7447", "tcp/s:7447"] },
                 zext: { limits: { MAX_STATIC_CONNECT: 1 } } }"#,
        )
        .unwrap_err();
        assert!(refused.starts_with("--config: z.json5: "), "{refused}");
        assert!(refused.contains("MAX_STATIC_CONNECT (1)"), "{refused}");
    }

    /// R311y843 — every key wz REPORTS as honoured, paired with whether the
    /// demo does anything at all with it.
    ///
    /// R311y842 built the reader and its own report calls all fourteen keys
    /// "honoured", but only six reached a flag. The other eight were ingested
    /// and DROPPED at this boundary, which is worse than never reading them:
    /// the report is the surface an operator checks, and
    /// `--config z.json5: honoured [..., "transport/link/tx/lease"]` printed by
    /// a node that goes on to announce its own hard-coded ten-second lease is a
    /// truthful statement about the reader and a false one about the node.
    ///
    /// Each row is a CONTROL / VARIANT pair over the same expansion so the argv
    /// difference is attributable to the ONE key that differs — a variant that
    /// merely gains an endpoint would otherwise credit the key for the
    /// endpoint's flag. A key that changes nothing must be NAMED in
    /// `config_keys_the_demo_drops()`: the discipline
    /// `UNHONOURED_UPSTREAM_CONFIG_KEYS` applies to zenoh's surface, applied
    /// one level down to wz's own.
    ///
    /// The table is also checked for COVERAGE against `HONOURED_CONFIG_KEYS`,
    /// so a fifteenth honoured key cannot be added without stating here what
    /// the demo does with it.
    ///
    /// Every document names its `mode`: a `--config` run reads a silent one as
    /// a router, as zenohd does, and these rows are about their keys rather
    /// than about the role.
    const LISTEN_ONLY: &str = r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#;
    const CONNECT_ONLY: &str = r#"{ mode: "peer", connect: { endpoints: ["tcp/r:7447"] } }"#;
    const LISTEN_TLS: &str = r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447"] } }"#;
    const CONNECT_TLS: &str = r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447"] } }"#;
    /// Both links that read the certificate material, so a build with either one
    /// has an endpoint its flag is emitted for.
    const LISTEN_TLS_AND_QUIC: &str =
        r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447", "quic/0.0.0.0:7448"] } }"#;
    const CONNECT_TLS_AND_QUIC: &str =
        r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447", "quic/r:7448"] } }"#;
    /// R311y845 — the argv half of the scouting socket: what `--scout-*`
    /// parses, and what an unset flag resolves to.
    ///
    /// The FALLBACK case is the one that needs a test of its own. Every other
    /// witness in this round — the reader's, the expansion's, Layer M's — is
    /// driven by a config that NAMES the address, so a resolver that ignored
    /// the defaults (or one that ignored the address) can still pass some of
    /// them. Both directions are pinned here.
    #[test]
    fn the_scouting_socket_resolves_to_what_was_named_or_to_zenohs_own_default() {
        let socket = |text: &str| text.parse::<std::net::SocketAddr>().expect("a socket");

        // Nothing named -> zenoh's default socket, untouched.
        let bare = parse_scout_socket(&argv(&["--scout"])).unwrap();
        assert_eq!(bare, ScoutSocketArgs::default());
        assert_eq!(bare.socket(), socket("224.0.0.224:7446"));

        // Named -> BOTH halves move. A resolver that took the group and kept
        // the default port would pass a group-only assertion.
        let moved = parse_scout_socket(&argv(&[
            "--scout",
            "--scout-addr",
            "224.0.0.99:7999",
            "--scout-iface",
            "eth0",
            "--scout-ttl",
            "4",
        ]))
        .unwrap();
        assert_eq!(moved.socket(), socket("224.0.0.99:7999"));
        assert_eq!(moved.interface.as_deref(), Some("eth0"));
        assert_eq!(moved.ttl, Some(4));

        // A group of the other family is read as the config reader reads the key: upstream types
        // it as a socket address of either family.
        let v6 = parse_scout_socket(&argv(&["--scout", "--scout-addr", "[ff05::231]:7511"]))
            .expect("an IPv6 scouting socket");
        assert_eq!(v6.socket(), socket("[ff05::231]:7511"));

        // A malformed socket is REFUSED at the argv boundary, so the resolver
        // is never handed one — the same refusal the config reader makes, in
        // the same words, because the failure it prevents is the same node that
        // starts and joins nothing. A zenoh-pico group locator is another
        // library's key, and an unbracketed IPv6 address is no socket.
        for bad in [
            "224.0.0.99",
            "not-an-address",
            "udp/224.0.0.99:7999",
            "ff05::231:7511",
        ] {
            let err = parse_scout_socket(&argv(&["--scout", "--scout-addr", bad])).unwrap_err();
            assert!(err.contains("--scout-addr"), "{err}");
        }
        assert!(parse_scout_socket(&argv(&["--scout", "--scout-ttl", "x"]))
            .unwrap_err()
            .contains("--scout-ttl"));
    }

    /// R311y845 — the control for the three scouting-socket keys. A peer with
    /// no endpoints is a workable topology precisely BECAUSE multicast scouting
    /// is on by default: it has something to discover, which is what
    /// `validate()` checks for. Paired with a `--scout` command line (see
    /// `cli_for`), so no role flag expands and the argv delta is the one key.
    const SCOUT_ONLY: &str = r#"{ mode: "peer" }"#;

    /// The invocation a key is applicable IN.
    ///
    /// R311y844 — two of the flags this table drives carry a command-line
    /// PRECONDITION and exit(2) without it (`--scout-timeout-ms requires
    /// --scout`, `--query-timeout-ms requires --query`), so the expansion
    /// withholds them there and a fixture that did not supply the precondition
    /// would read the withholding as "the key reaches nothing". Both sides of a
    /// pair get the same cli, so the delta stays attributable to the one key
    /// that differs.
    fn cli_for(key: &str) -> &'static [&'static str] {
        match key {
            "queries_default_timeout" => &["--config", "z.json5", "--query", "demo/**"],
            // R311y845 — the three scouting-socket keys carry the same
            // `--scout` precondition as the budget above, and for the same
            // reason the round had to measure rather than assume: without it
            // the demo exits(2), so an expansion that emitted them anyway would
            // turn a valid stock config into a node that refuses to start.
            // R2145 (item 209) — `scouting/multicast/enabled` joins them, and
            // for the same reason: the switch's effect is what the socket keys
            // do, so its fixture needs the run that lets them speak.
            "scouting/timeout"
            | "scouting/multicast/address"
            | "scouting/multicast/interface"
            | "scouting/multicast/ttl"
            | "scouting/multicast/enabled" => &["--config", "z.json5", "--scout"],
            // R311y846 — the answering direction's precondition is `--peer`,
            // not `--scout`: the responder is spawned from `run_peer`, and
            // `--scout` is a one-shot Initiator that exits on its first
            // discovery, which has nothing to answer with.
            "scouting/multicast/listen" => &["--config", "z.json5", "--peer", "tcp/127.0.0.1:0"],
            // R2141 — the DIALLING direction's precondition is `--peer` alone,
            // narrower than the answering one's `--peer` OR `--router-hat`: only
            // the peer mesh loop owns a dial-intent stream to post into, which is
            // upstream's shape too (a router's multicast `autoconnect` default is
            // the empty set).
            "scouting/multicast/autoconnect" | "scouting/multicast/autoconnect_strategy" => {
                &["--config", "z.json5", "--peer", "tcp/127.0.0.1:0"]
            }
            // R311y849 — the re-dial schedule's precondition is a run that
            // RE-DIALS. It named `--peer` here, because that was the arm y849
            // WIRED (the `--router-hat` arm had read the flag since R311y786 and
            // the peer arm accepted and dropped it, so a fixture pointed at the
            // router would have passed against the defect).
            //
            // R2158 (open-debt item 230) moves it to the CLIENT lifecycle, and
            // the reason is this table's contract with
            // `config_keys_the_demo_drops`: a row whose invocation reaches
            // nothing must be a key that list names, and after this round the
            // list names none. `--peer` is a sink only where `routing-peer` is
            // compiled, so a row pointed at it would report "reaches nothing" on
            // `--features zenoh-config` alone while the client supervisor — the
            // sink that IS in that build — sat untested. The peer and
            // router-hat halves keep their own witness in
            // `the_retry_schedule_reaches_only_the_modes_that_own_a_connect_list`,
            // which types both roles and covers the drop-in case for each.
            //
            // `--reconnect` rides along because it is the lifecycle R2158 wired.
            // Now the one-shot client is a sink too (its startup
            // connect phase), so the row would reach without it; it stays so the
            // row keeps naming the arm it was written for.
            "connect/retry" => &[
                "--config",
                "z.json5",
                "--connect",
                "tcp/r:7447",
                "--reconnect",
            ],
            // `connect/timeout_ms` reaches a one-shot client in
            // every build, so its row names that run rather than `--peer`,
            // which a build without the mesh features cannot reach.
            "connect/timeout_ms" => &["--config", "z.json5", "--connect", "tcp/127.0.0.1:7447"],
            // R2159 (open-debt item 229) — the LIFECYCLE keys (five until
            // `connect/timeout_ms` moved above), whose
            // precondition is a run-mode with a startup PHASE to bound, which is
            // `--peer` or `--router-hat`. `--peer` is named for the reason the
            // rows above name it: these builds compile it, and a row pointed at
            // the arm this table cannot reach would report "reaches nothing"
            // against a sink that exists.
            //
            // ⚠ On a build with NEITHER mesh feature these four are exactly the
            // rows `config_keys_the_demo_drops` names, and the assertion that
            // "reaches nothing" equals that list is what forces the two to agree
            // — the contract `connect/retry`'s note above describes, now with a
            // live population again.
            "connect/exit_on_failure"
            // R2950 — the peer's start window has the `--peer` run as its
            // one sink, the same row the lifecycle keys name.
            | "scouting/delay"
            | "open/return_conditions/connect_scouted"
            | "listen/retry"
            | "listen/timeout_ms"
            | "listen/exit_on_failure" => &["--config", "z.json5", "--peer", "tcp/127.0.0.1:0"],
            // Item 751 — the partition's sinks are the two region-hat run modes,
            // and `--peer` is the one every build with a sink compiles.
            "gateway/south" => &["--config", "z.json5", "--peer", "tcp/127.0.0.1:0"],
            // R2788 — `plugins`' precondition is the one run-mode that runs a
            // storage manager. A file cannot select it (`mode` never maps to
            // it), so the row types it, and the role-parity sweep below skips
            // this row by MEASURING that the file supplies a different role.
            // The build whose one storage host is the cooperative engine's types that engine too.
            "plugins" if !cfg!(feature = "adminspace-config-hotreload") => &[
                "--config",
                "z.json5",
                "--coop-engine",
                "--storage-host",
                "tcp/127.0.0.1:0",
            ],
            "plugins" => &["--config", "z.json5", "--storage-host", "tcp/127.0.0.1:0"],
            // `plugins_loading/enabled` and `search_dirs` are the node's that loads the plugins
            // of a library, the `--coop-engine` storage host's.
            "plugins_loading/enabled" | "plugins_loading/search_dirs" => &[
                "--config",
                "z.json5",
                "--coop-engine",
                "--storage-host",
                "tcp/127.0.0.1:0",
            ],
            _ => &["--config", "z.json5"],
        }
    }

    /// `(key, control, variant)` — the variant differs from the control in
    /// exactly the one key, and must NAME it.
    fn honoured_key_fixtures() -> Vec<(&'static str, &'static str, &'static str)> {
        vec![
            (
                "mode",
                LISTEN_ONLY,
                r#"{ mode: "router", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
            ),
            (
                "listen/endpoints",
                CONNECT_ONLY,
                r#"{ mode: "peer", connect: { endpoints: ["tcp/r:7447"] },
                     listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
            ),
            (
                "connect/endpoints",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     connect: { endpoints: ["tcp/r:7447"] } }"#,
            ),
            // R2145 (open-debt item 209) — the control NAMES the direction the
            // variant refuses. The switch carries no flag of its own, so a
            // control with nothing to withhold leaves the two expansions
            // identical and the key derives as reaching nothing --
            // `every_key_the_reader_calls_honoured_reaches_the_demo_or_is_named_as_dropped`
            // measured exactly that against this row, and it was right.
            (
                "scouting/multicast/enabled",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     scouting: { multicast: { address: "224.0.0.99:7999" } } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     scouting: { multicast: { enabled: false,
                                              address: "224.0.0.99:7999" } } }"#,
            ),
            (
                "timestamping/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     timestamping: { enabled: true } }"#,
            ),
            // R2626 — `true`, because upstream ships `false`: a fixture naming
            // the default would report the key reaching the demo while the
            // expansion correctly emitted nothing for it.
            (
                "timestamping/drop_future_timestamp",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     timestamping: { drop_future_timestamp: true } }"#,
            ),
            // Item 751 — a custom partition, because the preset is what the node
            // already runs and a fixture naming it reaches nothing.
            (
                "gateway/south",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     gateway: { south: [{ filters: [{ modes: ["peer"] }] }] } }"#,
            ),
            (
                "transport/unicast/max_links",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { max_links: 9 } } }"#,
            ),
            // R2758 — 5, away from the 1000 default, so the fixture proves the
            // document reached the demo rather than that both ends happened to
            // agree on a default.
            (
                "transport/unicast/max_sessions",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { max_sessions: 5 } } }"#,
            ),
            (
                "transport/unicast/open_timeout",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { open_timeout: 2500 } } }"#,
            ),
            // `qos` RESOLVES to true in stock zenoh, so a document that names
            // only `lowlatency` describes a node that cannot start. Both sides
            // of this pair name `qos: false` — which adds nothing, since the
            // expansion acts on a named `true` — so the delta stays the one key.
            (
                "transport/unicast/lowlatency",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { qos: { enabled: false } } } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { qos: { enabled: false },
                                             lowlatency: true } } }"#,
            ),
            (
                "transport/unicast/qos/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { qos: { enabled: true } } } }"#,
            ),
            (
                "transport/unicast/compression/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { unicast: { compression: { enabled: true } } } }"#,
            ),
            (
                "transport/link/tx/batch_size",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { batch_size: 4096 } } } }"#,
            ),
            (
                "transport/link/tx/lease",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { lease: 3000 } } } }"#,
            ),
            (
                "transport/link/tx/sequence_number_resolution",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { sequence_number_resolution: "16bit" } } } }"#,
            ),
            // R2925 — the queue sizes and the two congestion waits.
            (
                "transport/link/tx/queue/size/control",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { control: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/real_time",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { real_time: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/interactive_high",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { interactive_high: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/interactive_low",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { interactive_low: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/data_high",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { data_high: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/data",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { data: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/data_low",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { data_low: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/background",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { size: { background: 4 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: {
                       congestion_control: { drop: { wait_before_drop: 3000 } } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: {
                       congestion_control: { drop: { max_wait_before_drop_fragments: 30000 } } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/congestion_control/block/wait_before_close",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: {
                       congestion_control: { block: { wait_before_close: 7000000 } } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/batching/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { batching: { enabled: false } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/batching/time_limit",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { batching: { time_limit: 5 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/allocation/mode",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tx: { queue: { allocation: { mode: "init" } } } } } }"#,
            ),
            (
                "transport/link/rx/max_message_size",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { rx: { max_message_size: 65536 } } } }"#,
            ),
            (
                "transport/link/rx/buffer_size",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { rx: { buffer_size: 262140 } } } }"#,
            ),
            (
                "adminspace/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     adminspace: { enabled: true } }"#,
            ),
            (
                "adminspace/permissions/read",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     adminspace: { enabled: true, permissions: { read: false } } }"#,
            ),
            (
                "adminspace/permissions/write",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     adminspace: { enabled: true, permissions: { write: true } } }"#,
            ),
            // R311y844 — the ten keys wz already acted on, each paired with the
            // flag that has carried it since long before the reader existed.
            (
                "id",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     id: "0102030405060708" }"#,
            ),
            (
                "namespace",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     namespace: "demo/ns" }"#,
            ),
            (
                "queries_default_timeout",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     queries_default_timeout: 12000 }"#,
            ),
            // R2568 — honoured by R2567. This row exists so the table stays
            // universal; the key reaches NOTHING here and is pinned in
            // `config_keys_the_demo_drops()` for the first of that list's two
            // kinds — no sink at all in this binary, because the demo carries
            // the §5.16 interceptor knobs and no auth plane.
            // The vacuity guard still bites: the reader must NAME the key from
            // this document, which is what makes "reaches nothing" a measured
            // claim about the DEMO rather than about a typo in this table.
            (
                "transport/auth/usrpwd/dictionary_file",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { usrpwd: {
                       dictionary_file: "/etc/wz/usrpwd.txt" } } } }"#,
            ),
            // The initiator half, one row each, for the dictionary's reason: the table stays
            // universal, the key reaches nothing in this binary (it has no auth plane to
            // present a credential with), and the reader must NAME it from its own document.
            (
                "transport/auth/usrpwd/user",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { usrpwd: { user: "alice" } } } }"#,
            ),
            (
                "transport/auth/usrpwd/password",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { usrpwd: { password: "s3cret" } } } }"#,
            ),
            // R2650 — `low_pass_filter`, the first interceptor key with a reader.
            // A dropped key like the rows above, so the pair proves the expansion
            // does NOT change: what it must show is that the reader NAMES the key
            // from this document, which is what the vacuity guard needs.
            //
            // The filter is spelled the way a real zenohd would take it: the two
            // required members present (`messages` and `key_exprs` are `NEVec`
            // upstream, so an empty list is a refusal rather than a wildcard) and
            // `size_limit` UNQUOTED, because a quoted number is a type error here
            // exactly as it is for a transport weight.
            (
                "low_pass_filter",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     low_pass_filter: [ { messages: ["put"],
                                          key_exprs: ["demo/**"],
                                          size_limit: 8192 } ] }"#,
            ),
            // R2651 — `downsampling`'s pair. Both required members present
            // (`messages` and `rules` are `NEVec` upstream) and `freq` UNQUOTED,
            // because a quoted rate is a type error here exactly as a quoted
            // weight is.
            (
                "downsampling",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     downsampling: [ { messages: ["put"],
                                       rules: [ { key_expr: "demo/**",
                                                  freq: 0.5 } ] } ] }"#,
            ),
            // R2652 — the five `access_control/*` keys, ONE ROW PER KEY so the
            // table stays universal, and each document states ONLY its own key
            // from the subtree. That is what the vacuity guard needs: a single
            // row naming all five would prove the reader saw the subtree and say
            // nothing about which of the five it read.
            //
            // ⚠ The three LIST keys are stated WITHOUT the joins that would make
            // them a working policy, and deliberately: a document naming
            // `policies` alone names a rule id nothing defines, which a real
            // zenohd PARSES and refuses later when it compiles the ACL. These
            // rows are about the reader naming the key, and the compile's own
            // refusals are `AclCompileError`'s tests.
            (
                "access_control/default_permission",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     access_control: { default_permission: "allow" } }"#,
            ),
            (
                "access_control/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     access_control: { enabled: true } }"#,
            ),
            (
                "access_control/policies",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     access_control: { policies: [ { rules: ["r1"],
                                                     subjects: ["s1"] } ] } }"#,
            ),
            (
                "access_control/rules",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     access_control: { rules: [ { id: "r1",
                                                  key_exprs: ["demo/**"],
                                                  messages: ["put"],
                                                  permission: "deny" } ] } }"#,
            ),
            (
                "access_control/subjects",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     access_control: { subjects: [ { id: "s1",
                                                     usernames: ["alice"] } ] } }"#,
            ),
            // R2627 — the pubkey identity, one row per key so the table stays
            // universal. Each reaches NOTHING here (no auth plane) and is pinned
            // in `config_keys_the_demo_drops()`. The vacuity guard bites as it
            // does for the dictionary: the reader must NAME each key from its
            // own document. Values are placeholders the demo never decodes.
            (
                "transport/auth/pubkey/private_key_file",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { pubkey: {
                       private_key_file: "/etc/wz/pubkey.key" } } } }"#,
            ),
            (
                "transport/auth/pubkey/private_key_pem",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { pubkey: {
                       private_key_pem: "PLACEHOLDER-PRIVATE-PEM" } } } }"#,
            ),
            (
                "transport/auth/pubkey/public_key_file",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { pubkey: {
                       public_key_file: "/etc/wz/pubkey.pem" } } } }"#,
            ),
            (
                "transport/auth/pubkey/public_key_pem",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { auth: { pubkey: {
                       public_key_pem: "PLACEHOLDER-PUBLIC-PEM" } } } }"#,
            ),
            (
                "routing/interests/timeout",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     routing: { interests: { timeout: 9000 } } }"#,
            ),
            (
                "scouting/timeout",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     scouting: { timeout: 2500 } }"#,
            ),
            (
                "transport/multicast/qos/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { multicast: { qos: { enabled: true } } } }"#,
            ),
            // 9, away from upstream's 1000, so the delta is a value the file asked for.
            (
                "transport/multicast/max_sessions",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { multicast: { max_sessions: 9 } } }"#,
            ),
            // R2063 (open-debt item 214) — the non-default value, for the reason
            // the `scouting/multicast/listen` row above states: the delta this
            // gate looks for is a VALUE the file asked for. R2896 (item 751):
            // `peer-to-peer` is now what an absent flag means, so `linkstate`.
            (
                "routing/peer/mode",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     routing: { peer: { mode: "linkstate" } } }"#,
            ),
            (
                "transport/shared_memory/enabled",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { shared_memory: { enabled: true } } }"#,
            ),
            // The certificate three need an endpoint of a link that reads them: the
            // expansion withholds the flags on a node with no such link, so a tcp
            // control would read the withholding as "the key reaches nothing". Both
            // links are named, because a build with either one is a sink.
            (
                "transport/link/tls/root_ca_certificate",
                CONNECT_TLS_AND_QUIC,
                r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447", "quic/r:7448"] },
                     transport: { link: { tls: { root_ca_certificate: "/etc/ca.pem" } } } }"#,
            ),
            (
                "transport/link/tls/listen_certificate",
                LISTEN_TLS_AND_QUIC,
                r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447", "quic/0.0.0.0:7448"] },
                     transport: { link: { tls: { listen_certificate: "/etc/srv.pem" } } } }"#,
            ),
            (
                "transport/link/tls/listen_private_key",
                LISTEN_TLS_AND_QUIC,
                r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447", "quic/0.0.0.0:7448"] },
                     transport: { link: { tls: { listen_private_key: "/etc/srv.key" } } } }"#,
            ),
            // The mutual-TLS four, each against the TLS endpoint of the side it configures, so a
            // control without a TLS link cannot read a withholding as "reaches nothing".
            (
                "transport/link/tls/connect_certificate",
                CONNECT_TLS,
                r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447"] },
                     transport: { link: { tls: { connect_certificate: "/etc/cli.pem" } } } }"#,
            ),
            (
                "transport/link/tls/connect_private_key",
                CONNECT_TLS,
                r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447"] },
                     transport: { link: { tls: { connect_private_key: "/etc/cli.key" } } } }"#,
            ),
            (
                "transport/link/tls/enable_mtls",
                LISTEN_TLS,
                r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447"] },
                     transport: { link: { tls: { enable_mtls: true } } } }"#,
            ),
            (
                "transport/link/tls/verify_name_on_connect",
                CONNECT_TLS,
                r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447"] },
                     transport: { link: { tls: { verify_name_on_connect: false } } } }"#,
            ),
            // The expiry teardown takes no tls endpoint: like the buffers, it is each kind's
            // configuration whether or not the node opens a link of that kind.
            (
                "transport/link/tls/close_link_on_expiration",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tls: { close_link_on_expiration: true } } } }"#,
            ),
            (
                "transport/link/protocols",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { protocols: ["tcp"] } } }"#,
            ),
            (
                "qos/network",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     qos: { network: [ { messages: ["put"], overwrite: { express: true } } ] } }"#,
            ),
            // R2593 — the per-link-kind socket buffers. The control is the same
            // listen without the key, so the delta is the one `--link-config`.
            (
                "transport/link/tcp/so_rcvbuf",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tcp: { so_rcvbuf: 4096 } } } }"#,
            ),
            (
                "transport/link/tcp/so_sndbuf",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tcp: { so_sndbuf: 8192 } } } }"#,
            ),
            (
                "transport/link/tls/so_rcvbuf",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tls: { so_rcvbuf: 4096 } } } }"#,
            ),
            (
                "transport/link/tls/so_sndbuf",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { tls: { so_sndbuf: 8192 } } } }"#,
            ),
            // The unixpipe kind's FIFO mode, onto `--link-config unixpipe#file_mask=<n>`.
            (
                "transport/link/unixpipe/file_access_mask",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     transport: { link: { unixpipe: { file_access_mask: 432 } } } }"#,
            ),
            // R311y845 — the scouting SOCKET. Both sides of each pair are a
            // `--scout` invocation (see `cli_for`), so the control expands to
            // nothing and the delta is the one key. Each value is deliberately
            // NOT the upstream default, so a demo that kept its compiled-in
            // group would show no argv difference and fail here.
            (
                "scouting/multicast/address",
                SCOUT_ONLY,
                r#"{ mode: "peer", scouting: { multicast: { address: "224.0.0.99:7999" } } }"#,
            ),
            (
                "scouting/multicast/interface",
                SCOUT_ONLY,
                r#"{ mode: "peer", scouting: { multicast: { interface: "eth0" } } }"#,
            ),
            (
                "scouting/multicast/ttl",
                SCOUT_ONLY,
                r#"{ mode: "peer", scouting: { multicast: { ttl: 4 } } }"#,
            ),
            // R311y846 — whether the node ANSWERS. The control names `false`
            // rather than omitting the key, so the delta is the VALUE and not
            // the key's presence: an expansion that emitted the flag whenever
            // the key was mentioned would pass a present/absent pair and fail
            // this one. Upstream's default is `true`, so `false` is also the
            // half a node would be surprised by.
            (
                "scouting/multicast/listen",
                r#"{ mode: "peer", scouting: { multicast: { listen: false } } }"#,
                r#"{ mode: "peer", scouting: { multicast: { listen: true } } }"#,
            ),
            // R311y849 — the control states NO retry block, so the delta is the
            // whole flag rather than a changed number. That is the honest
            // control here: `None` and zenoh's defaults BEHAVE alike, so a
            // control carrying `1000,4000,2` would differ from the variant only
            // in digits and would pass against an expansion that emitted the
            // flag unconditionally.
            // R2158 (open-debt item 230) — `mode: "client"`, matching `cli_for`'s
            // move to the client lifecycle. The role must be the SAME one the
            // row types, or `a_role_the_file_supplies_honours_every_key_a_typed_
            // role_does` measures the two invocations as different nodes and
            // skips the row — the file's `mode:` is what supplies `--connect`
            // when the typed role is stripped.
            (
                "connect/retry",
                r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] } }"#,
                r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"],
                     retry: { period_init_ms: 250, period_max_ms: 9000,
                              period_increase_factor: 1.5 } } }"#,
            ),
            // R2141 (open-debt item 223) — the two keys that make the multicast
            // plane DIAL. Both controls state the key at a value that is what the
            // absent flag already means, so the delta is the VALUE and not the
            // key's presence — the `scouting/multicast/listen` discipline four
            // rows up. For the matcher that value is `[]` (dial nobody, which is
            // exactly a run with no `--scout-autoconnect`); for the strategy it is
            // `"always"`, upstream's own default and the one `parse_scout_
            // autoconnect` installs when the flag is absent.
            (
                "scouting/multicast/autoconnect",
                r#"{ mode: "peer", scouting: { multicast: { autoconnect: [] } } }"#,
                r#"{ mode: "peer", scouting: { multicast:
                     { autoconnect: ["router", "peer"] } } }"#,
            ),
            // The strategy's control carries the MATCHER at the variant's value
            // too, so the delta stays the one key: without it the control would
            // emit no `--scout-autoconnect` at all, the variant's strategy flag
            // would be withheld for want of its precondition, and the row would
            // compare two nothings.
            (
                "scouting/multicast/autoconnect_strategy",
                r#"{ mode: "peer", scouting: { multicast:
                     { autoconnect: ["router", "peer"],
                       autoconnect_strategy: "always" } } }"#,
                r#"{ mode: "peer", scouting: { multicast:
                     { autoconnect: ["router", "peer"],
                       autoconnect_strategy:
                         { to_router: "always", to_peer: "greater-zid" } } } }"#,
            ),
            // R2159 (open-debt item 229) — the connection-retry LIFECYCLE.
            //
            // Every control STATES the key at upstream's own resolved value for
            // this mode, so the delta is the VALUE and not the key's presence —
            // the `scouting/multicast/listen` discipline. That matters more here
            // than anywhere above, because these keys' defaults are what wz
            // already did: a control that merely omitted the key would differ
            // from the variant in whether a flag appeared at all, and would pass
            // against an expansion that emitted it unconditionally.
            //
            // Each control also names `listen`, because `mode: "peer"` selects
            // the binding run-mode and the endpoint is what the expansion needs
            // to emit it.
            // R2950 — the peer's start window. Each control STATES upstream's
            // default, so the delta is the value.
            (
                "scouting/delay",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     scouting: { delay: 500 } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     scouting: { delay: 1500 } }"#,
            ),
            (
                "open/return_conditions/connect_scouted",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     open: { return_conditions: { connect_scouted: true } } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     open: { return_conditions: { connect_scouted: false } } }"#,
            ),
            (
                "connect/timeout_ms",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     connect: { timeout_ms: -1 } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     connect: { timeout_ms: 5000 } }"#,
            ),
            (
                "connect/exit_on_failure",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     connect: { exit_on_failure: false } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     connect: { exit_on_failure: true } }"#,
            ),
            (
                "listen/retry",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"],
                     retry: { period_init_ms: 1000, period_max_ms: 4000,
                              period_increase_factor: 2 } } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"],
                     retry: { period_init_ms: 250, period_max_ms: 9000,
                              period_increase_factor: 1.5 } } }"#,
            ),
            (
                "listen/timeout_ms",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"],
                     timeout_ms: 0 } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"],
                     timeout_ms: 1500 } }"#,
            ),
            (
                "listen/exit_on_failure",
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"],
                     exit_on_failure: true } }"#,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"],
                     exit_on_failure: false } }"#,
            ),
            // R2633 — `mode: "router"` on BOTH sides, because this key expands
            // only for the run mode that owns a routers network: a `peer`
            // document would make the pair differ by nothing and report the key
            // as reaching no behaviour. The control states no weight (which is
            // what an unset key means) and the variant states one, so the argv
            // difference is attributable to this key alone.
            (
                "routing/router/linkstate/transport_weights",
                r#"{ mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] } }"#,
                r#"{ mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                     routing: { router: { linkstate: { transport_weights:
                       [ { dst_zid: "b1b2c3d4", weight: 200 } ] } } } }"#,
            ),
            // R2788 — the section, one storage in it; see `cli_for` for the
            // run-mode it reaches.
            (
                "plugins",
                r#"{ mode: "peer" }"#,
                r#"{ mode: "peer", plugins: { storage_manager: { storages:
                     { demo: { key_expr: "demo/**", volume: "memory" } } } } }"#,
            ),
            // The by-name lookup turned on, the one value the absent flag does not mean.
            (
                "plugins_loading/enabled",
                r#"{ mode: "peer" }"#,
                r#"{ mode: "peer", plugins_loading: { enabled: true } }"#,
            ),
            // §5.23 `adminspace-core` — a value, which the peer run-mode's
            // adminspace serves.
            (
                "metadata",
                r#"{ mode: "peer" }"#,
                r#"{ mode: "peer", metadata: { name: "strawberry" } }"#,
            ),
            // One directory, on the storage host `cli_for` names.
            (
                "plugins_loading/search_dirs",
                r#"{ mode: "peer" }"#,
                r#"{ mode: "peer", plugins_loading: { search_dirs: ["/opt/wz/plugins"] } }"#,
            ),
            // One aggregate each, which an empty list (the default) is not. A client
            // document makes the run the one-shot client, which every build compiles.
            (
                "aggregation/subscribers",
                r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] } }"#,
                r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] },
                     aggregation: { subscribers: ["demo/**"] } }"#,
            ),
            (
                "aggregation/publishers",
                r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] } }"#,
                r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] },
                     aggregation: { publishers: ["demo/**"] } }"#,
            ),
            // One filter, which the empty default list is not; every run counts.
            (
                "stats/filters",
                LISTEN_ONLY,
                r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                     stats: { filters: [{ key: "demo/**" }] } }"#,
            ),
        ]
    }

    #[test]
    fn every_key_the_reader_calls_honoured_reaches_the_demo_or_is_named_as_dropped() {
        let fixtures = honoured_key_fixtures();

        // COVERAGE, both directions: a new honoured key with no row here would
        // otherwise be silently untested, and a row for a key the reader no
        // longer honours would be testing nothing.
        // R2230 (open-debt items 579 / 582) — the union of BOTH honoured lists.
        // What the demo must reach is what the READER applies, and
        // `routing/peer/mode` left `HONOURED_CONFIG_KEYS` because upstream
        // deprecated the key to a no-op, not because wz stopped reading it.
        // Comparing against the surface half alone would have dropped the one
        // fixture that proves a honoured extension reaches the demo.
        let mut want: Vec<&str> = HONOURED_CONFIG_KEYS
            .iter()
            .chain(WZ_EXTENSION_HONOURED_KEYS)
            .copied()
            .collect();
        let mut got: Vec<&str> = fixtures.iter().map(|(k, _, _)| *k).collect();
        want.sort_unstable();
        got.sort_unstable();
        assert_eq!(
            got, want,
            "the fixture table and HONOURED_CONFIG_KEYS have diverged"
        );
        for dropped in config_keys_the_demo_drops() {
            assert!(
                HONOURED_CONFIG_KEYS.contains(&dropped),
                "{dropped} is pinned as dropped but is not a honoured key"
            );
        }

        let mut reached_nothing: Vec<&str> = Vec::new();
        for (key, control, variant) in &fixtures {
            // A key whose reader is a capability this build was made without: the variant states
            // an instruction the build cannot carry out, so the reader refuses it by the key's
            // name, and the key reaches nothing here.
            if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
                let refused = expand_as_a_build_with_every_link(cli_for(key), variant)
                    .expect_err("an instruction to a capability the build lacks is refused");
                assert!(refused.contains(*key), "{key}: {refused}");
                reached_nothing.push(key);
                continue;
            }
            let cli = cli_for(key);
            let base = expand_as_a_build_with_every_link(cli, control)
                .unwrap_or_else(|e| panic!("{key}: the control config is not readable: {e}"));
            let with = expand_as_a_build_with_every_link(cli, variant)
                .unwrap_or_else(|e| panic!("{key}: the variant config is not readable: {e}"));
            // Vacuity guard: a fixture that does not actually name the key
            // would report "dropped" for a typo in this table.
            assert!(
                with.named.contains(key),
                "{key}: the variant does not name it (named = {:?})",
                with.named
            );
            if with.added == base.added {
                reached_nothing.push(key);
            }
        }

        reached_nothing.sort_unstable();
        let mut pinned: Vec<&str> = config_keys_the_demo_drops();
        // A key the daemon form decides over the file reaches nothing by
        // design: zenohd writes it whatever the file says, so the control
        // already does what the variant asks for. A key this build also drops
        // is pinned once.
        pinned.extend(keys_the_daemon_form_decides());
        pinned.sort_unstable();
        pinned.dedup();
        assert_eq!(
            reached_nothing, pinned,
            "a key the report calls honoured reaches no behaviour and is not \
             named in config_keys_the_demo_drops() (or one named there now does \
             something and should be removed)"
        );
    }

    /// R2139 (unregistered open-debt item 227) — A ROLE THE FILE SUPPLIES MUST
    /// HONOUR EVERY KEY A TYPED ROLE DOES.
    ///
    /// # The defect, and why every existing test was blind to it
    ///
    /// The expansion checks a flag's preconditions before emitting it —
    /// `--connect-retry` needs a run mode that owns a connect list,
    /// `--scout-listen` needs one that answers scouts — and it reads the run
    /// mode off the command line. But the expansion ITSELF puts `--peer` /
    /// `--router-hat` into `added` when the file carries `mode:`, and `added` is
    /// not the command line. A precondition that consults only what was TYPED
    /// therefore gets the answer exactly backwards: it works for an operator who
    /// spelled the role out, and fails for `wz-ap-demo --config their.json5`,
    /// which is the only invocation the config path exists for.
    ///
    /// R311y849 measured two instances, and one of them —
    /// `scouting/multicast/listen` — HAD SHIPPED BROKEN since R311y846: the
    /// round that made a wz node findable by stock zenoh left it invisible on
    /// precisely the path it was written to serve. Nothing caught it because
    /// `cli_for` TYPES the role for exactly the rows whose keys have a role
    /// precondition, so the whole fixture table asks the easy half of the
    /// question.
    ///
    /// # What this derives rather than lists
    ///
    /// The population is `honoured_key_fixtures()`, which the test above pins
    /// equal to `HONOURED_CONFIG_KEYS` in BOTH directions — so a new honoured
    /// key cannot arrive without a row here, and cannot arrive without this
    /// sweep seeing it. The roles come from `RUN_MODE_ROLES`, not from a list
    /// written here.
    ///
    /// A row is IN SCOPE when, with its typed role stripped, the file still
    /// supplies a role — which is MEASURED per row rather than decided by
    /// classifying flags. `--scout` is a role the expansion never emits, so a
    /// row that types it drops out by that measurement instead of by a rule
    /// someone has to maintain. Every out-of-scope row is counted WITH ITS
    /// REASON, and an empty in-scope set fails: a sweep of nothing would pass
    /// forever and read as coverage.
    ///
    /// # Why the comparison needs no per-key knowledge
    ///
    /// THE DELTA CANCELS THE ROLE. Each row is expanded twice per invocation —
    /// control and variant — and the role's own flags appear in both, so
    /// `variant.added − control.added` contains the key's effect and nothing
    /// else. Comparing that delta between "role typed" and "role from the file"
    /// is therefore a question about the key, not about the role, and it needs
    /// no table saying which flag each key should produce.
    ///
    /// # Why this WAS `#[cfg]`-gated, and why it no longer is
    ///
    /// R2139 gated it. The two role-gated keys were the two whose sinks were
    /// feature-gated: `config_keys_the_demo_drops` DROPS
    /// `scouting/multicast/listen` without `scouting-responder`, and it dropped
    /// `connect/retry` without `routing-peer` or `router-hat-router`. On a build
    /// lacking them, both in-scope rows expanded to NOTHING in both invocations,
    /// the deltas matched trivially, and this test passed having proved nothing
    /// — MEASURED: on `--features zenoh-config` alone it reported "2 row(s)
    /// checked" and stayed green with y849's fix reverted. That is the empty
    /// population wearing a disguise, and the in-scope floor could not see it
    /// because the rows were present.
    ///
    /// R2158 (open-debt item 230) removed the second half of that gate by
    /// removing its subject: the client `--reconnect` supervisor is an
    /// UNGATED sink for `connect/retry`, so that row is non-vacuous in every
    /// build and this test always has at least one. Keeping the `cfg` would be a
    /// rule outliving the limitation it describes, which is open-debt item 47's
    /// class, so it is paid here rather than left. The `scouting-responder` half
    /// went with it: it was never load-bearing on its own — it named the OTHER
    /// row, and the vacuity derivation below already handles a row whose sink
    /// this build lacks.
    ///
    /// A row whose typed invocation reaches nothing is still DERIVED as either a
    /// no-sink skip (the key is in `config_keys_the_demo_drops`) or a FAILURE
    /// (it is not, so the row has stopped testing what it claims), and an empty
    /// in-scope set still fails.
    #[test]
    fn a_role_the_file_supplies_honours_every_key_a_typed_role_does() {
        let roles: Vec<&str> = RUN_MODE_ROLES.iter().map(|(flag, _)| *flag).collect();
        // The flags the daemon form adds for a run-mode whatever the file says,
        // which belong to the role as the role flags do.
        let role_flags: Vec<String> = roles
            .iter()
            .flat_map(|role| daemon_admin_flags(Some(*role)))
            .collect();
        // `variant.added` minus `control.added`, which is the key's own effect,
        // less the run-mode flags themselves.
        //
        // The role flags are left out because one key chooses the role itself:
        // a `plugins` section that declares a storage makes the FILE select
        // `--storage-host`, so the role flag is part of that key's effect in the
        // supplied invocation and cannot be in the typed one, where the operator
        // already chose it. What this test compares is every OTHER flag the key
        // produces, and that comparison is unchanged for every other key.
        let delta = |base: &StockConfigExpansion, with: &StockConfigExpansion| -> Vec<String> {
            with.added
                .iter()
                .filter(|a| {
                    !base.added.contains(a)
                        && !roles.contains(&a.as_str())
                        && !role_flags.contains(a)
                })
                .cloned()
                .collect()
        };
        let mut checked: Vec<&str> = Vec::new();
        let mut skipped: Vec<(&str, &str)> = Vec::new();

        for (key, control, variant) in honoured_key_fixtures() {
            // The variant is refused in a build without the key's capability (the test above holds
            // that), so there is no behaviour for the two invocations to differ in.
            if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
                skipped.push((
                    key,
                    "the key's reader is a capability this build was made without",
                ));
                continue;
            }
            let typed = cli_for(key);
            let typed_roles: Vec<&str> = typed
                .iter()
                .copied()
                .filter(|a| roles.contains(a))
                .collect();
            if typed_roles.is_empty() {
                skipped.push((key, "this row types no run-mode role"));
                continue;
            }
            // Drop the role flag AND its value: `--peer tcp/127.0.0.1:0` is one
            // argument pair, and leaving the locator behind would hand the
            // parser a bare positional.
            let mut stripped: Vec<&str> = Vec::new();
            let mut skip_value = false;
            for arg in typed {
                if skip_value {
                    skip_value = false;
                    continue;
                }
                if roles.contains(arg) {
                    skip_value = true;
                    continue;
                }
                stripped.push(arg);
            }

            let base_dropped = expand_as_a_build_with_every_link(&stripped, control)
                .unwrap_or_else(|e| panic!("{key}: control, role dropped: {e}"));
            let with_dropped = expand_as_a_build_with_every_link(&stripped, variant)
                .unwrap_or_else(|e| panic!("{key}: variant, role dropped: {e}"));

            // MEASURED, not classified: does the file supply THE SAME role that
            // was typed? "Some role" is not enough, and the first cut of this
            // test proved it by manufacturing a defect. `scouting/timeout` types
            // `--scout` while its file carries `mode: "peer"`, so dropping the
            // flag turns a scouting one-shot into a peer — a DIFFERENT NODE,
            // whose withholding of a scout timeout is correct. Requiring the
            // same role also retires the rule the class memory states by hand
            // (`--scout` is a role the expansion never emits, so only a typed
            // one can exist): that now falls out of the measurement instead of
            // being maintained beside it.
            let supplied_same = typed_roles
                .iter()
                .all(|r| with_dropped.added.iter().any(|a| a == r));
            if !supplied_same {
                skipped.push((
                    key,
                    "the file supplies no role, or a different one than the row \
                     types, so the two invocations are different nodes",
                ));
                continue;
            }

            let base_typed = expand_as_a_build_with_every_link(typed, control)
                .unwrap_or_else(|e| panic!("{key}: control, role typed: {e}"));
            let with_typed = expand_as_a_build_with_every_link(typed, variant)
                .unwrap_or_else(|e| panic!("{key}: variant, role typed: {e}"));

            // VACUITY, derived. A row whose TYPED invocation emits nothing has
            // no behaviour for the dropped one to differ from, so comparing the
            // two proves nothing — and it compares EQUAL, which is the direction
            // that reads as coverage. Whether that is legitimate is not a
            // judgement call: the build either has a sink for this key or it
            // does not, and `config_keys_the_demo_drops` is the answer.
            if delta(&base_typed, &with_typed).is_empty() {
                assert!(
                    config_keys_the_demo_drops().contains(&key),
                    "{key}: the TYPED invocation emits nothing, so this row \
                     compares two empty deltas and proves nothing — yet the key \
                     is not one this build drops. Either the fixture stopped \
                     naming the key or its sink went away silently."
                );
                skipped.push((key, "this build has no sink for the key"));
                continue;
            }

            assert_eq!(
                delta(&base_typed, &with_typed),
                delta(&base_dropped, &with_dropped),
                "{key}: the key reaches different behaviour depending on whether \
                 the ROLE was typed or supplied by the file's `mode:`. The \
                 expansion puts a file-supplied role in `added`, so a \
                 precondition that reads only the typed command line withholds \
                 this key from `wz-ap-demo --config <file>` — the one invocation \
                 the config path exists for. Check the precondition with \
                 `rest.iter().chain(exp.added.iter())`.\n\
                 typed argv   = {typed:?}\n\
                 dropped argv = {stripped:?}"
            );
            checked.push(key);
        }

        // A sweep of nothing passes forever. This one has to be looking at
        // something, and the count is printed so a shrinking population is
        // visible rather than silent.
        assert!(
            !checked.is_empty(),
            "no fixture row types a run-mode role that the file can also \
             supply, so this test checked NOTHING. Either `cli_for` stopped \
             typing roles or `honoured_key_fixtures` lost its role-gated rows — \
             say which, in the round that did it."
        );
        // Every out-of-scope row, with its reason. A lumped count is how a
        // shortfall stops being auditable.
        eprintln!(
            "role-parity: {} row(s) checked ({}), {} out of scope",
            checked.len(),
            checked.join(", "),
            skipped.len()
        );
        for (key, why) in &skipped {
            eprintln!("  skip {key} — {why}");
        }
    }

    /// R2140 (unregistered open-debt item 219) — WHEN A FLAG IS EMITTED, THE
    /// ARGV CARRIES THE PRECONDITION `main` WILL REFUSE IT WITHOUT.
    ///
    /// # The gap, in the item's own words
    ///
    /// The drop-in e2e leg covers ONE INVOCATION: a tcp-connecting client with
    /// `--publish`. Keys that apply only to a listening node, a `tls/` link,
    /// `--query` or `--scout` are NAMED by its fixture and their flags are
    /// WITHHELD, so that leg proves "withholding does not break the node" and
    /// says nothing about "when emitted, the flag is right". The census unit
    /// fixtures do supply those preconditions — but they read the argv STRING
    /// and never ask what the binary would do with it.
    ///
    /// R311y844 measured the failure this leaves open: an expansion that emitted
    /// `--scout-timeout-ms` unconditionally turned a VALID stock config into a
    /// node that exits(2) with `--scout-timeout-ms requires --scout`.
    ///
    /// # What this derives, and from where
    ///
    /// The refusals are read out of the binary's OWN SOURCE with `include_str!`
    /// — the idiom the `--help` sweep in this module already uses — so a new
    /// `X requires Y` arrives inside this gate instead of beside it. ⚠ THE
    /// MESSAGES SPAN LINES: `--query-timeout-ms requires --query` is written as
    /// a `\`-continued literal, and a line-at-a-time reader finds four of these
    /// where there are more. `string_literals` returns the whole literal, and
    /// the continuation is flattened here.
    ///
    /// ⚠ R2141 — TWO files, and the second is this round's correction. R2140
    /// read `main.rs` alone and its doc said "the refusals are `main`'s own",
    /// which was true of the refusals that existed and is not a property of the
    /// program: a flag PAIR validated inside its own parser refuses in `args.rs`
    /// and is printed by `main`, and the gate could not see it. Measured when
    /// `--scout-autoconnect-strategy requires --scout-autoconnect` landed here:
    /// the derivation still reported 10 rules and skipped the new flag as
    /// unreached, so the rule that existed was enforced against nothing. The
    /// population is "every refusal the BINARY makes", so the reader takes both
    /// files. Moving the refusal into `main.rs` instead would have split one
    /// parser's validation across two files to suit its auditor.
    ///
    /// FEATURE preconditions (`--peer requires the \`routing-peer\` feature`)
    /// are counted and skipped: they are facts about the build, not about the
    /// argv, and the expansion already answers them through `cfg!` and
    /// `config_keys_the_demo_drops`.
    ///
    /// # Why the SHAPES are a set and not one
    ///
    /// That is the whole of item 219. Each fixture row is expanded in three
    /// shapes — the one `cli_for` builds to meet that key's own precondition,
    /// the bare drop-in (`--config` and nothing else), and the drop-in the e2e
    /// leg actually performs (`--publish`/`--value`). A flag emitted in any of
    /// them is checked in that one.
    #[test]
    fn every_flag_the_expansion_emits_carries_the_precondition_main_refuses_without() {
        // R2141 — both files the binary refuses from; see the doc above.
        const REFUSAL_SOURCES: &[&str] = &[include_str!("main.rs"), include_str!("args.rs")];

        // `(flag, alternatives)`: a refusal reading `X requires --a or --b` is
        // satisfied by EITHER, so a rule carries every flag the sentence offers
        // (`refusal_alternatives`; item 751's `--gateway-south` offers four).
        let mut pairs: Vec<(String, Vec<String>)> = Vec::new();
        let mut feature_gated: Vec<String> = Vec::new();
        for lit in REFUSAL_SOURCES.iter().flat_map(|s| string_literals(s)) {
            let flat = flatten(lit);
            // R2141 — the `wz-ap-demo: ` prefix is OPTIONAL. `main` carries it in
            // its own refusals and ADDS it to the ones a parser in `args.rs`
            // hands back (`eprintln!("wz-ap-demo: {msg}")`), so requiring it here
            // is requiring the refusal to live in one particular file. The
            // filters below are what keep this tight: a literal with no `--`
            // before ` requires ` produces no rule.
            let body = flat.strip_prefix("wz-ap-demo: ").unwrap_or(flat.as_str());
            let Some((before, after)) = body.split_once(" requires ") else {
                continue;
            };
            let Some(flag) = first_flag(before) else {
                continue;
            };
            if after.contains("feature") && !after.trim_start().starts_with("--") {
                feature_gated.push(flag);
                continue;
            }
            let Some(needs) = refusal_alternatives(after) else {
                continue;
            };
            if !pairs.iter().any(|(f, n)| *f == flag && *n == needs) {
                pairs.push((flag, needs));
            }
        }

        // The derivation must have found something. A parser that silently
        // stopped recognising these messages would make every sweep below pass
        // over an empty set of rules.
        assert!(
            !pairs.is_empty(),
            "no `<flag> requires <flag>` refusal was derived from the binary's \
             own source, so this gate has no rules to enforce. Either the \
             messages were reworded or this reader broke."
        );

        // THE SHAPES. `cli_for` meets the row's own precondition; the other two
        // are the drop-in invocations, one of them the one the e2e leg performs.
        const DROP_IN: &[&str] = &["--config", "z.json5"];
        const DROP_IN_PUBLISH: &[&str] = &[
            "--config",
            "z.json5",
            "--publish",
            "demo/x",
            "--value",
            "hi",
        ];

        let mut checked: Vec<String> = Vec::new();
        let mut violations: Vec<String> = Vec::new();
        let mut emitted_seen: Vec<String> = Vec::new();

        for (key, _control, variant) in honoured_key_fixtures() {
            for shape in [cli_for(key), DROP_IN, DROP_IN_PUBLISH] {
                let Ok(out) = expand_as_a_build_with_every_link(shape, variant) else {
                    // A shape this row's config cannot be read in is not a
                    // finding here; the coverage test above owns readability.
                    continue;
                };
                let argv: Vec<&str> = out.argv.iter().map(String::as_str).collect();
                for flag in &out.added {
                    if !emitted_seen.contains(flag) {
                        emitted_seen.push(flag.clone());
                    }
                }
                for (flag, needs) in &pairs {
                    if !argv.contains(&flag.as_str()) {
                        continue;
                    }
                    checked.push(format!("{key}/{flag}"));
                    if !needs.iter().any(|n| argv.contains(&n.as_str())) {
                        let needs = needs.join("` or `");
                        violations.push(format!(
                            "{key} in shape {shape:?}: the argv carries `{flag}` \
                             without `{needs}`, and main refuses exactly that \
                             pair — a valid stock config would expand into a \
                             node that exits(2). argv = {argv:?}"
                        ));
                    }
                }
            }
        }

        assert!(violations.is_empty(), "{}", violations.join("\n"));

        // A sweep of nothing passes forever. At least one row/shape must have
        // actually put a refusable flag in front of the rules.
        assert!(
            !checked.is_empty(),
            "no fixture row in any shape produced an argv carrying a flag main \
             can refuse, so this gate checked NOTHING. The rules exist ({} \
             pair(s)) and {} distinct flag(s) were emitted, so either the \
             shapes stopped reaching them or the emissions changed.",
            pairs.len(),
            emitted_seen.len()
        );

        // The breakdown, because a total is not auditable. Named skips only:
        // a rule whose flag no shape ever emits, and the feature rules that are
        // about the build rather than the argv.
        let unreached: Vec<&str> = pairs
            .iter()
            .filter(|(f, _)| !checked.iter().any(|c| c.ends_with(f.as_str())))
            .map(|(f, _)| f.as_str())
            .collect();
        eprintln!(
            "argv-precondition: {} rule(s) derived from the binary's own source, \
             {} check(s) over {} row(s) x 3 shape(s); {} flag(s) emitted in total",
            pairs.len(),
            checked.len(),
            honoured_key_fixtures().len(),
            emitted_seen.len()
        );
        for (flag, needs) in &pairs {
            eprintln!("  rule {flag} requires {}", needs.join(" or "));
        }
        for flag in &unreached {
            eprintln!("  skip {flag} — no shape emits it, so no argv here can break the rule");
        }
        for flag in &feature_gated {
            eprintln!("  skip {flag} — its precondition is a cargo feature, not an argv flag");
        }
    }

    /// R2145 (unregistered open-debt item 209) — A DOCUMENT THAT DISABLES
    /// MULTICAST SCOUTING EXPANDS NONE OF THE DIRECTIONS IT ALSO NAMES.
    ///
    /// # Upstream, cited rather than assumed
    ///
    /// `zenoh/src/net/runtime/orchestrator.rs:197` reads
    /// `scouting/multicast/enabled` into a local `scouting`, and `:213` calls
    /// `start_scout(listen, autoconnect, addr, ifaces)` only `if scouting`. So
    /// `listen`, `autoconnect`, `address` and `interface` are INERT upstream
    /// under `enabled: false`, whatever they say.
    ///
    /// # What this binary did before
    ///
    /// The key was the one row in `config_keys_the_demo_drops` naming a key with
    /// no sink AT ALL rather than a sink this build compiles out, so the same
    /// document expanded to `--scout-listen` and the socket flags: a node that
    /// joined the group and answered beacons on the group it had just been told
    /// not to use. Item 209 filed that as "reaches no sink"; it is also a parity
    /// defect, which is why the fix is a withholding and not a new flag.
    ///
    /// # Why `--scout` is not in the list
    ///
    /// It is a ROLE the operator types and this expansion never emits.
    /// Withholding what the operator typed is the topology rewrite item 209
    /// warned against; the switch withholds what the FILE asks for.
    #[test]
    #[cfg(all(feature = "scouting-responder", feature = "routing-peer"))]
    fn a_document_that_disables_multicast_scouting_expands_none_of_its_directions() {
        const DIRECTIONS: [&str; 4] = [
            "--scout-listen",
            "--scout-addr",
            "--scout-iface",
            "--scout-ttl",
        ];
        fn body(enabled: bool) -> String {
            format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
                   scouting: {{ multicast: {{ enabled: {enabled}, listen: true,
                                            address: "224.0.0.99:7999",
                                            interface: "lo", ttl: 1 }} }} }}"#
            )
        }

        // THE CONTROL FIRST, and inside this test rather than beside it: without
        // it, a case that passes because the expansion emits NOTHING would read
        // as coverage. Same document, one word different.
        let on = expand(&["--config", "z.json5"], &body(true)).unwrap();
        for flag in DIRECTIONS {
            assert!(
                on.added.iter().any(|a| a == flag),
                "the control stopped emitting {flag}, so the case below proves \
                 nothing: {:?}",
                on.added
            );
        }

        let off = expand(&["--config", "z.json5"], &body(false)).unwrap();
        for flag in DIRECTIONS {
            assert!(
                !off.added.iter().any(|a| a == flag),
                "the document disables multicast scouting and the expansion \
                 emitted {flag} anyway -- the node joins the group it was told \
                 not to use: {:?}",
                off.added
            );
        }

        // AND THE OPERATOR IS TOLD WHICH SWITCH DID IT. Each direction has a
        // precondition of its own, so a report naming one of those would send
        // the reader to the wrong key.
        let reasons = off.read_but_not_applied_with_reasons();
        let listen = reasons
            .iter()
            .find(|line| line.starts_with("scouting/multicast/listen ("))
            .unwrap_or_else(|| panic!("the withheld key is in neither half: {reasons:?}"));
        assert!(
            listen.contains("disables multicast scouting"),
            "{listen}: the reason must name the switch that did it"
        );

        // The switch's OWN line, in both directions. `AlreadyTheBehaviour` is
        // true of `false` only BECAUSE of the withholding above -- before it,
        // the same line was a lie.
        for exp in [&on, &off] {
            let effect = exp
                .effects
                .iter()
                .find(|(k, _)| *k == "scouting/multicast/enabled")
                .map(|(_, e)| *e)
                .unwrap_or_else(|| {
                    panic!("no decision site spoke for the switch: {:?}", exp.effects)
                });
            assert_eq!(effect, KeyEffect::AlreadyTheBehaviour);
        }
    }

    /// R2063 (open-debt item 214) — EVERY UPSTREAM KEY THIS DEMO'S `--help`
    /// CITES IS ONE THE READER HONOURS.
    ///
    /// # The population, and why it is worth a gate of its own
    ///
    /// Item 214 records that `UNHONOURED_UPSTREAM_CONFIG_KEYS` mixes two
    /// unrelated things under one name -- "wz cannot do this" and "the reader
    /// has not learned it yet" -- and that sweeping all 82 is a round of its
    /// own. It also points at a CHEAP SLICE that does not have to wait for that
    /// sweep: the demo's own usage text cites upstream keys by path, and a key
    /// this program tells an operator it implements had better be one the
    /// reader can read.
    ///
    /// That population is six lines, derived here from the usage text rather
    /// than listed, so a seventh citation arrives inside the gate instead of
    /// beside it.
    ///
    /// # The two spellings, and why both are swept
    ///
    /// Upstream writes these paths with slashes and zenoh's own documentation
    /// writes them with dots; this file does BOTH (`transport/link/tx/lease` at
    /// one line, `routing.peer.mode` at another). A sweep that knew only one
    /// form would have found five keys and reported the sixth as prose --
    /// which is exactly the citation that turned out to be unhonoured.
    #[test]
    fn every_upstream_key_the_usage_text_cites_is_one_the_reader_honours() {
        // The usage text as it ships, read rather than re-typed.
        let usage = include_str!("usage.rs");

        // A citation is `zenoh <path>` where the path has at least two
        // segments in either spelling. Trailing punctuation is stripped
        // because these appear inside sentences and parentheses.
        let mut cited: Vec<String> = Vec::new();
        for line in usage.lines() {
            let mut rest = line;
            while let Some(at) = rest.find("zenoh ") {
                rest = &rest[at + "zenoh ".len()..];
                let token: String = rest
                    .chars()
                    .take_while(|c| {
                        c.is_ascii_alphanumeric() || *c == '_' || *c == '/' || *c == '.'
                    })
                    .collect();
                let token = token.trim_end_matches('.').to_string();
                let slashed = token.replace('.', "/");
                if !slashed.is_empty() && slashed.contains('/') && !cited.contains(&slashed) {
                    cited.push(slashed);
                }
            }
        }
        cited.sort();

        // ── ANTI-VACUITY ─────────────────────────────────────────────────
        // A regex that stopped matching would find nothing and agree with
        // everything. The count is not pinned -- a new citation should not red
        // here, it should be CHECKED below -- but the sweep must reach the
        // scale item 214 measured.
        assert!(
            cited.len() >= 5,
            "the usage text cites {} upstream key(s); the sweep, not the file, \
             is what changed: {cited:?}",
            cited.len()
        );
        assert!(
            cited.iter().any(|k| k.contains('.') || k.contains('/')),
            "every citation must be a PATH: {cited:?}"
        );
        // A path that ends at a separator was cut by the wrap of its line: the key the operator
        // reads is not the one the reader is asked about, so the citation keeps its path whole.
        let cut: Vec<&String> = cited.iter().filter(|k| k.ends_with('/')).collect();
        assert!(
            cut.is_empty(),
            "the usage text cites {cut:?}, a path its line wrap cut short: keep \
             `zenoh <path>` on one line"
        );

        // ── THE CLAIM ────────────────────────────────────────────────────
        // R2230 (open-debt items 579 / 582) — a honoured EXTENSION keeps the
        // promise too. `--help` cites `routing/peer/mode` and the reader still
        // applies it; what changed is that upstream deprecated the key, which is
        // a fact about zenoh and not about whether this program does what its
        // own help text says.
        let unhonoured: Vec<&String> = cited
            .iter()
            .filter(|k| {
                !HONOURED_CONFIG_KEYS.contains(&k.as_str())
                    && !WZ_EXTENSION_HONOURED_KEYS.contains(&k.as_str())
            })
            .collect();
        assert!(
            unhonoured.is_empty(),
            "this program's own `--help` tells an operator it implements \
             {unhonoured:?}, and the config reader does not know those keys. A \
             citation is a PROMISE: either honour the key or stop naming it. \
             Cited: {cited:?}"
        );
    }

    /// Every double-quoted string literal in `src`, escapes left as written.
    ///
    /// Deliberately naive -- it does not know a comment from code -- because
    /// the two sweeps below want OVER-inclusion: a flag named in a comment and
    /// nowhere else is still a flag someone will type.
    fn string_literals(src: &str) -> Vec<&str> {
        let bytes = src.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'"' {
                i += 1;
                continue;
            }
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != b'"' {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            let end = j.min(bytes.len());
            if src.is_char_boundary(start) && src.is_char_boundary(end) {
                out.push(&src[start..end]);
            }
            i = end + 1;
        }
        out
    }

    /// A refusal literal with its `\`-continuations flattened.
    fn flatten(lit: &str) -> String {
        let mut out = String::new();
        let mut chars = lit.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            // A `\` before whitespace is a line continuation; anything else
            // is an ordinary escape and is kept as written.
            if chars.peek().is_some_and(|n| n.is_whitespace()) {
                while chars.peek().is_some_and(|n| n.is_whitespace()) {
                    chars.next();
                }
                out.push(' ');
            } else {
                out.push(c);
            }
        }
        out
    }

    /// The first `--flag` token in `text`.
    fn first_flag(text: &str) -> Option<String> {
        let at = text.find("--")?;
        let token: String = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        (token.len() > 2).then_some(token)
    }

    /// The flags a refusal offers after its ` requires `, any one of which
    /// satisfies it, or `None` when it offers none.
    ///
    /// The sentence lists them as English does: `--a`, `--a or --b`, or
    /// `--a, --b or --c`. Cut at ` or ` and `, `, the first item holds the
    /// leading flag and each later item names one more while it opens with
    /// `--`; the first that does not ends the list, so a parenthesis that
    /// happens to say "or" adds nothing.
    fn refusal_alternatives(after: &str) -> Option<Vec<String>> {
        let mut items = after.split(" or ").flat_map(|segment| segment.split(", "));
        let leading = items.next().and_then(first_flag)?;
        Some(
            core::iter::once(leading)
                .chain(
                    items
                        .take_while(|item| item.trim_start().starts_with("--"))
                        .filter_map(first_flag),
                )
                .collect(),
        )
    }

    /// A refusal that offers its alternatives as a list is satisfied by each
    /// member of it: `main` refuses `--gateway-south` without `--router-hat`,
    /// `--peer`, `--client-node` or `--connect`, and a reader that kept only the
    /// flags around ` or ` would hold a peer document to a rule `main` does not
    /// make.
    #[test]
    fn a_refusal_offers_every_flag_its_sentence_lists() {
        assert_eq!(
            refusal_alternatives(
                "--router-hat, --peer or --client-node \
                 (only the region-hat forwarder serves a partitioned south)"
            ),
            Some(vec![
                String::from("--router-hat"),
                String::from("--peer"),
                String::from("--client-node"),
            ])
        );
        assert_eq!(
            refusal_alternatives("--reply <text> or --reply-err <text>"),
            Some(vec![String::from("--reply"), String::from("--reply-err")])
        );
        assert_eq!(
            refusal_alternatives("--query (the timeout binds to the pending entry)"),
            Some(vec![String::from("--query")])
        );
        // The list ends at its first item that is not a flag, so the flags a
        // parenthesis names after it are not alternatives.
        assert_eq!(
            refusal_alternatives("--connect (an acceptor, or a scout, has none; --listen, --peer)"),
            Some(vec![String::from("--connect")])
        );
        assert_eq!(refusal_alternatives("the `routing-peer` feature"), None);

        // The rule as `main` states it, read out of its source the way the sweep
        // reads it.
        let derived: Vec<Vec<String>> = string_literals(include_str!("main.rs"))
            .into_iter()
            .map(flatten)
            .filter_map(|lit| {
                lit.split_once("--gateway-south requires ")
                    .and_then(|(_, after)| refusal_alternatives(after))
            })
            .collect();
        assert_eq!(
            derived,
            [vec![
                String::from("--router-hat"),
                String::from("--peer"),
                String::from("--client-node"),
                String::from("--connect"),
            ]],
            "main's one `--gateway-south` refusal and the four run modes it admits"
        );
    }

    /// Whether `added` carries `flag` with `value` as its argument.
    fn carries(added: &[String], flag: &str, value: &str) -> bool {
        added
            .windows(2)
            .any(|pair| pair[0] == flag && pair[1] == value)
    }

    /// A key that reaches one flag per link is applied only when every link the
    /// run opens for it carries the file's value: a typed value on one of them
    /// outranks the others, and no link at all is the caller's verdict.
    #[test]
    fn a_key_on_several_links_is_applied_only_where_every_one_carries_it() {
        let none = KeyEffect::WithheldFromThisRun("no link");
        assert_eq!(combined_link_effect(&[], none), none);
        assert_eq!(
            combined_link_effect(&[KeyEffect::Expanded], none),
            KeyEffect::Expanded
        );
        assert_eq!(
            combined_link_effect(
                &[KeyEffect::AlreadyOnTheCommandLine, KeyEffect::Expanded],
                none
            ),
            KeyEffect::Expanded
        );
        assert_eq!(
            combined_link_effect(&[KeyEffect::AlreadyOnTheCommandLine], none),
            KeyEffect::AlreadyOnTheCommandLine
        );
        assert_eq!(
            combined_link_effect(
                &[KeyEffect::Expanded, KeyEffect::OverriddenOnTheCommandLine],
                none
            ),
            KeyEffect::OverriddenOnTheCommandLine
        );
        assert_eq!(
            combined_link_effect(
                &[
                    KeyEffect::OverriddenOnTheCommandLine,
                    KeyEffect::AlreadyOnTheCommandLine
                ],
                none
            ),
            KeyEffect::OverriddenOnTheCommandLine
        );
    }

    /// The certificate material is upstream's for the `tls/` and the `quic/`
    /// link alike, so each key reaches the flag of every link this binary was
    /// built with, on the side the key configures: a build with one link names
    /// that link's flag, a build with both names both, and a build with neither
    /// has no sink. A reader without either link refuses the key by name.
    #[test]
    fn the_certificate_keys_reach_every_built_link_that_reads_them() {
        let cases = [
            (
                "transport/link/tls/root_ca_certificate",
                ["--tls-ca", "--quic-ca"],
                "/etc/ca.pem",
                r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447", "quic/r:7448"] },
                     transport: { link: { tls: { root_ca_certificate: "/etc/ca.pem" } } } }"#,
            ),
            (
                "transport/link/tls/listen_certificate",
                ["--tls-cert", "--quic-cert"],
                "/etc/srv.pem",
                r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447", "quic/0.0.0.0:7448"] },
                     transport: { link: { tls: { listen_certificate: "/etc/srv.pem" } } } }"#,
            ),
            (
                "transport/link/tls/listen_private_key",
                ["--tls-key", "--quic-key"],
                "/etc/srv.key",
                r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447", "quic/0.0.0.0:7448"] },
                     transport: { link: { tls: { listen_private_key: "/etc/srv.key" } } } }"#,
            ),
        ];
        for (key, [tls_flag, quic_flag], value, file) in cases {
            let read = expand_as_a_build_with_every_link(&["--config", "z.json5"], file);
            if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
                let refused = read.expect_err("a key whose reader the build lacks is refused");
                assert!(refused.contains(key), "{key}: {refused}");
                continue;
            }
            let ex = read.unwrap_or_else(|e| panic!("{key}: {e}"));
            assert_eq!(
                carries(&ex.added, tls_flag, value),
                cfg!(feature = "tls"),
                "{key} reaches {tls_flag} exactly where the tls link is built: {:?}",
                ex.added
            );
            assert_eq!(
                carries(&ex.added, quic_flag, value),
                cfg!(feature = "quic"),
                "{key} reaches {quic_flag} exactly where the quic link is built: {:?}",
                ex.added
            );
            let verdict = if cfg!(any(feature = "tls", feature = "quic")) {
                KeyEffect::Expanded
            } else {
                KeyEffect::NoSinkInThisBuild
            };
            assert_eq!(ex.effect(key), Some(verdict), "{key}");
        }
    }

    /// Each link's flag follows the endpoints of its own scheme on the key's own
    /// side: a node that dials only `quic/` gets `--quic-ca` and never
    /// `--tls-ca` (whose file the dial builder would open for no link), and a
    /// node that dials nothing gets neither, whatever it listens on.
    #[test]
    fn a_certificate_flag_follows_the_endpoints_of_its_own_link_and_side() {
        const KEY: &str = "transport/link/tls/root_ca_certificate";
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(KEY) {
            return;
        }
        let quic_only = expand_as_a_build_with_every_link(
            &["--config", "z.json5"],
            r#"{ mode: "peer", connect: { endpoints: ["quic/r:7448"] },
                 transport: { link: { tls: { root_ca_certificate: "/etc/ca.pem" } } } }"#,
        )
        .expect("a valid file");
        assert!(
            !quic_only.added.iter().any(|a| a == "--tls-ca"),
            "no tls dial, no --tls-ca: {:?}",
            quic_only.added
        );
        assert_eq!(
            carries(&quic_only.added, "--quic-ca", "/etc/ca.pem"),
            cfg!(feature = "quic"),
            "{:?}",
            quic_only.added
        );
        let withheld =
            KeyEffect::WithheldFromThisRun("this node dials no link that verifies by a root CA");
        let verdict = if cfg!(feature = "quic") {
            KeyEffect::Expanded
        } else if cfg!(feature = "tls") {
            withheld
        } else {
            KeyEffect::NoSinkInThisBuild
        };
        assert_eq!(quic_only.effect(KEY), Some(verdict));

        let listens_only = expand_as_a_build_with_every_link(
            &["--config", "z.json5"],
            r#"{ mode: "peer", listen: { endpoints: ["tls/0.0.0.0:7447", "quic/0.0.0.0:7448"] },
                 transport: { link: { tls: { root_ca_certificate: "/etc/ca.pem" } } } }"#,
        )
        .expect("a valid file");
        assert!(
            !listens_only
                .added
                .iter()
                .any(|a| a == "--tls-ca" || a == "--quic-ca"),
            "a root CA is a dial's, and this node dials nothing: {:?}",
            listens_only.added
        );
        let verdict = if cfg!(any(feature = "tls", feature = "quic")) {
            withheld
        } else {
            KeyEffect::NoSinkInThisBuild
        };
        assert_eq!(listens_only.effect(KEY), Some(verdict));
    }

    /// With both links built, a root CA the operator typed for one link stands
    /// there while the file's reaches the other, and the key is reported as
    /// overridden rather than applied: not every link carries it.
    #[cfg(all(feature = "tls", feature = "quic"))]
    #[test]
    fn a_typed_flag_for_one_link_leaves_the_file_on_the_other_and_is_reported() {
        const KEY: &str = "transport/link/tls/root_ca_certificate";
        let ex = expand_as_a_build_with_every_link(
            &["--config", "z.json5", "--tls-ca", "/mine.pem"],
            r#"{ mode: "peer", connect: { endpoints: ["tls/r:7447", "quic/r:7448"] },
                 transport: { link: { tls: { root_ca_certificate: "/etc/ca.pem" } } } }"#,
        )
        .expect("a valid file");
        assert!(
            carries(&ex.added, "--quic-ca", "/etc/ca.pem"),
            "{:?}",
            ex.added
        );
        assert!(
            !ex.added.iter().any(|a| a == "--tls-ca"),
            "the typed --tls-ca stands: {:?}",
            ex.added
        );
        assert_eq!(ex.effect(KEY), Some(KeyEffect::OverriddenOnTheCommandLine));
    }

    /// Upstream's client runs its partition's rules on every Open, so a client
    /// document's `gateway/south` reaches a one-shot `--connect` client, whose
    /// session announces the bound on its Open. A `--reconnect` client's
    /// supervisor reopens without a partition, so there the key is withheld and
    /// says why.
    #[test]
    fn a_one_shot_client_carries_the_south_partition_and_a_reconnecting_one_withholds_it() {
        const KEY: &str = "gateway/south";
        let file = r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] },
                        gateway: { south: [{ filters: [{ modes: ["peer"] }] }] } }"#;
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(KEY) {
            let refused = expand(&["--config", "z.json5"], file)
                .expect_err("a key whose reader the build lacks is refused");
            assert!(refused.contains(KEY), "{refused}");
            return;
        }
        let one_shot = expand(&["--config", "z.json5"], file).expect("a valid file");
        if config_keys_the_demo_drops().contains(&KEY) {
            assert_eq!(one_shot.effect(KEY), Some(KeyEffect::NoSinkInThisBuild));
            return;
        }
        assert!(
            one_shot.added.iter().any(|a| a == "--connect")
                && !one_shot.added.iter().any(|a| a == "--client-node"),
            "a client with no listen endpoint is the one-shot client: {:?}",
            one_shot.added
        );
        assert!(
            one_shot.added.iter().any(|a| a == "--gateway-south"),
            "{:?}",
            one_shot.added
        );
        assert_eq!(one_shot.effect(KEY), Some(KeyEffect::Expanded));

        let reconnecting =
            expand(&["--config", "z.json5", "--reconnect"], file).expect("a valid file");
        assert!(
            !reconnecting.added.iter().any(|a| a == "--gateway-south"),
            "{:?}",
            reconnecting.added
        );
        assert_eq!(
            reconnecting.effect(KEY),
            Some(KeyEffect::WithheldFromThisRun(
                "a --reconnect client reopens its link without a partition"
            ))
        );
    }

    /// The `--help` entry for one flag: its own line plus every continuation
    /// line under it, joined. A continuation is a printed line indented to the
    /// description column, which is how this file lays every entry out.
    fn usage_entry(src: &str, flag: &str) -> Option<String> {
        const DESCRIPTION_COLUMN: &str = "                             ";
        let head = format!("    --{flag} ");
        let literals = string_literals(src);
        let start = literals.iter().position(|l| l.starts_with(&head))?;
        let mut entry = literals[start].to_string();
        for line in &literals[start + 1..] {
            let Some(continuation) = line.strip_prefix(DESCRIPTION_COLUMN) else {
                break;
            };
            entry.push(' ');
            entry.push_str(continuation.trim());
        }
        Some(entry)
    }

    /// Every flag argv accepts is PRINTED by `--help`, or named below as a
    /// deliberate omission.
    ///
    /// WHY AN OMISSION IS A DEFECT AND NOT A SILENCE -- this file already makes
    /// the argument, about its other list: "an omission does not read as
    /// silence; it reads as 'that flag is off'". An operator reaching for wz in
    /// place of zenoh reads `--help` as the set of things this binary can do.
    ///
    /// The omissions are a set PINNED with a reason, not a count: a new
    /// undocumented flag fails here, and documenting a listed one fails here
    /// too, telling the author to shrink the list in the same commit.
    #[test]
    fn every_flag_the_parser_accepts_is_printed_or_declared_absent() {
        const MAIN: &str = include_str!("main.rs");
        const ARGS: &str = include_str!("args.rs");
        const RUNNER: &str = include_str!("runner.rs");
        // Item 900 — `--sessions` is parsed in its own module, so the sweep
        // reads that module too: a flag the parser accepts there is a flag.
        const SESSIONS: &str = include_str!("sessions.rs");
        const USAGE: &str = include_str!("usage.rs");

        // Stored WITHOUT the leading dashes on purpose: this list lives inside
        // args.rs, which the sweep below reads, and a dashed literal here would
        // enter its own population -- a flag deleted from the parser would then
        // still look present, which is the one way this gate could go quietly
        // blind.
        //
        // The same care applies to PROSE in this file. The sweep is deliberately
        // naive about comments (see string_literals), so a dashed flag written
        // inside quotes anywhere here becomes a flag it hunts for. That is not
        // a silent failure -- an illustration written that way fails this test
        // by name, which is how this very comment got rewritten.
        const UNDOCUMENTED: &[&str] = &[
            // The three are wire DRIVERS for an admin config write on another
            // node (a Put with a chosen payload, and its Delete twin), typed by a
            // test harness and by nobody else: an operator writing another
            // node's config uses a zenoh client, not this binary's tick loop.
            // They are one capability, so they are printed together or not at
            // all -- printing one would read as the others being absent.
            "del-key",
            "put-key",
            "put-payload",
        ];

        fn is_flag_name(name: &str) -> bool {
            name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        }

        let mut parser: Vec<&str> = Vec::new();
        for src in [MAIN, ARGS, RUNNER, SESSIONS] {
            for literal in string_literals(src) {
                if let Some(name) = literal.strip_prefix("--") {
                    if is_flag_name(name) {
                        parser.push(name);
                    }
                }
            }
        }
        parser.sort_unstable();
        parser.dedup();

        let mut printed: Vec<String> = Vec::new();
        for literal in string_literals(USAGE) {
            for tail in literal.split("--").skip(1) {
                let name: String = tail
                    .chars()
                    .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
                    .collect();
                if is_flag_name(&name) {
                    printed.push(name);
                }
            }
        }
        printed.sort_unstable();
        printed.dedup();

        // ── ANTI-VACUITY ─────────────────────────────────────────────────
        // Either sweep could stop matching and agree with everything. These
        // floors are far below the measured 106 / 62, so ordinary movement of
        // the argv surface does not touch them; only a broken sweep does.
        assert!(
            parser.len() >= 90,
            "the parser sweep found only {} flag(s); the sweep changed, not the file",
            parser.len()
        );
        assert!(
            printed.len() >= 50,
            "the usage sweep found only {} flag(s); the sweep changed, not the file",
            printed.len()
        );

        // ── THE CLAIM, BOTH DIRECTIONS ───────────────────────────────────
        let absent: Vec<&str> = parser
            .iter()
            .copied()
            .filter(|f| !printed.iter().any(|p| p == f))
            .collect();

        let unlisted: Vec<&&str> = absent
            .iter()
            .filter(|f| !UNDOCUMENTED.contains(f))
            .collect();
        assert!(
            unlisted.is_empty(),
            "argv accepts {unlisted:?} and `--help` never prints them. An \
             operator reads the help as what this binary can do, so an \
             undocumented flag reads as an absent capability. Print them, or \
             add them to UNDOCUMENTED and file why."
        );

        let now_documented: Vec<&&str> = UNDOCUMENTED
            .iter()
            .filter(|f| !absent.contains(*f))
            .collect();
        assert!(
            now_documented.is_empty(),
            "{now_documented:?} are listed as undocumented but `--help` now \
             prints them (or argv no longer accepts them). Shrink the list in \
             the same commit -- a backlog that cannot shrink is a count, not a \
             ratchet."
        );
    }

    /// Each run mode's `--help` entry names the zenoh wire role it announces.
    ///
    /// The flag names do NOT carry this: `--connect` announces `client` while
    /// naming neither, and `--router` announces `peer` -- only `--router-hat`
    /// announces `router`. An operator picking a flag by its name to stand in
    /// for a zenoh node therefore picks the wrong role, and nothing on the
    /// screen contradicts them. The role each mode announces is decided in
    /// `demo_session_init_params`, which is the SSOT this table follows.
    #[test]
    fn the_usage_text_names_the_wire_role_each_run_mode_announces() {
        const USAGE: &str = include_str!("usage.rs");

        // R2091 (open-debt item 508) — the pairs are READ OFF [`RUN_MODE_ROLES`]
        // rather than restated here. This test and the config expansion's `mode`
        // verdict ask the same question of the same flags, and a second copy of
        // the answer is a second thing to keep in step with
        // `demo_session_init_params`.
        //
        // `--storage-host` and `--scout` are excluded from the SWEEP, not from
        // the table: their usage entries describe a hosting mode and a discovery
        // step rather than a role an operator picks a node to be, so requiring
        // the phrase of them would be writing the test's convenience into the
        // help text.
        const NOT_PICKED_BY_ROLE: &[&str] = &["--storage-host", "--scout"];

        for (flag, whatami) in RUN_MODE_ROLES
            .iter()
            .filter(|(f, _)| !NOT_PICKED_BY_ROLE.contains(f))
        {
            let role = match whatami {
                WhatAmI::Router => "router",
                WhatAmI::Peer => "peer",
                WhatAmI::Client => "client",
            };
            let flag = flag.trim_start_matches("--");
            let entry = usage_entry(USAGE, flag)
                .unwrap_or_else(|| panic!("`--{flag}` has no entry in the usage text at all"));
            let phrase = format!("zenoh {role} role");
            assert!(
                entry.contains(&phrase),
                "`--{flag}` announces the {role} role on the wire and its help \
                 entry never says so. Expected the phrase `{phrase}` in: {entry}"
            );
        }
    }

    /// R311y849 — `connect/retry` reaches the flag in the runs that RE-DIAL and
    /// is WITHHELD everywhere else, spelled out rather than left to the census
    /// gate above (which only shows that the argv changed).
    ///
    /// The withholding half is the one worth a test. A `--listen`-only node has
    /// no parse for `--connect-retry` and exits(2) on it, so an expansion that
    /// emitted it would turn a valid operator config -- one that legitimately
    /// carries a retry block for the OTHER nodes in the deployment -- into a
    /// node that will not start. That is the failure R311y844 measured for four
    /// other flags and this file exists to keep measuring.
    ///
    /// R2158 (open-debt item 230) — THE CLIENT HALF, in both directions, and it
    /// is why the `cfg` came off this test. A `--connect --reconnect` run has
    /// a re-dial supervisor and therefore a sink. So does a bare
    /// `--connect` run now: its startup connect phase re-dials on this
    /// schedule when `connect/timeout_ms` permits, as upstream's client does.
    #[test]
    fn the_retry_schedule_reaches_only_the_modes_that_own_a_connect_list() {
        // A peer BINDS and dials, so the file carries both endpoint lists: the
        // role expansion produces `--peer` only from the pair, and a
        // connect-only file is a client dial however its `mode` reads.
        let file = r#"{ mode: "peer",
             listen: { endpoints: ["tcp/0.0.0.0:7447"] },
             connect: { endpoints: ["tcp/r:7447"],
                        retry: { period_init_ms: 250, period_max_ms: 9000,
                                 period_increase_factor: 1.5 } } }"#;

        // The re-dialling runs: the flag is emitted, in the parser's own
        // spelling. The third is R2158's -- a lifecycle rather than a mode, and
        // the one the whole of item 230 was about.
        for mode in [
            vec!["--config", "z.json5", "--peer", "tcp/127.0.0.1:0"],
            vec!["--config", "z.json5", "--router-hat", "tcp/127.0.0.1:0"],
            vec![
                "--config",
                "z.json5",
                "--connect",
                "tcp/r:7447",
                "--reconnect",
            ],
            // The one-shot client: its startup connect phase re-dials
            // on this schedule once `connect/timeout_ms` permits it.
            vec!["--config", "z.json5", "--connect", "tcp/r:7447"],
        ] {
            let out = expand(&mode, file).unwrap();
            let at = out
                .added
                .iter()
                .position(|a| a == "--connect-retry")
                .unwrap_or_else(|| panic!("{mode:?}: no --connect-retry in {:?}", out.added));
            assert_eq!(out.added[at + 1], "250,9000,1.5");
            // And the value the flag's own parser makes of it is the schedule
            // the file asked for -- the two halves are joined here rather than
            // asserted to look alike, because the string is the only thing the
            // expansion controls and the policy is the parser's.
            let policy = parse_connect_retry(&out.argv)
                .expect("the expansion must emit something its own parser accepts")
                .expect("the flag is present");
            assert_eq!(policy.period_init_ms, 250);
            assert_eq!(policy.period_max_ms, 9000);
            assert_eq!(policy.period_increase_factor, 1.5);
        }

        // Every other run: nothing. A `--listen` acceptor never dials at all,
        // so the flag would be a difference the file did not ask for.
        {
            let mode = vec!["--config", "z.json5", "--listen", "tcp/127.0.0.1:0"];
            let out = expand(&mode, file).unwrap();
            assert!(
                !out.added.iter().any(|a| a == "--connect-retry"),
                "{mode:?} never re-dials, so the schedule would pace nothing: \
                 {:?}",
                out.added
            );
        }

        // R2158 — the CLIENT DROP-IN, which is the invocation item 230 named:
        // the file supplies `mode: "client"` + its connect list and the
        // operator types only the lifecycle. The role reaches `added`, never
        // `rest`, so this is the same trap R2139 built a whole sweep for, asked
        // of the arm this round wired.
        let client_file = r#"{ mode: "client",
             connect: { endpoints: ["tcp/r:7447"],
                        retry: { period_init_ms: 250, period_max_ms: 9000,
                                 period_increase_factor: 1.5 } } }"#;
        let client_drop_in = expand(&["--config", "z.json5", "--reconnect"], client_file).unwrap();
        assert!(
            client_drop_in.added.iter().any(|a| a == "--connect"),
            "the file's `mode: client` must supply the dial: {:?}",
            client_drop_in.added
        );
        let at = client_drop_in
            .added
            .iter()
            .position(|a| a == "--connect-retry")
            .unwrap_or_else(|| {
                panic!(
                    "the client drop-in dropped the schedule: {:?}",
                    client_drop_in.added
                )
            });
        assert_eq!(client_drop_in.added[at + 1], "250,9000,1.5");

        // And the SAME document without the lifecycle flag: a one-shot client.
        // It gets the schedule too, for its startup connect phase.
        // This was the control asserting the opposite ("a one-shot client
        // never re-dials"), which held only of the client DEFAULT budget.
        let one_shot = expand(&["--config", "z.json5"], client_file).unwrap();
        assert!(
            one_shot.added.iter().any(|a| a == "--connect"),
            "the one-shot drop-in must still dial: {:?}",
            one_shot.added
        );
        assert!(
            one_shot.added.iter().any(|a| a == "--connect-retry"),
            "a one-shot client's connect phase is paced by the schedule: {:?}",
            one_shot.added
        );

        // THE DROP-IN CASE, and the one this round nearly shipped broken. When
        // the operator names no role, the file supplies one -- and the `--peer`
        // it supplies goes into `added`, never into the command line. A
        // precondition test that looked only at what was TYPED would withhold
        // the flag from the single invocation the whole config path exists for:
        // `wz-ap-demo --config their.json5` and nothing else.
        let drop_in = expand(&["--config", "z.json5"], file).unwrap();
        assert!(
            drop_in.added.iter().any(|a| a == "--peer"),
            "the file's `mode: peer` must supply the role: {:?}",
            drop_in.added
        );
        let at = drop_in
            .added
            .iter()
            .position(|a| a == "--connect-retry")
            .unwrap_or_else(|| {
                panic!(
                    "the config-only invocation dropped the schedule: {:?}",
                    drop_in.added
                )
            });
        assert_eq!(drop_in.added[at + 1], "250,9000,1.5");

        // An operator who typed the flag keeps it: the file supplies defaults,
        // it does not overrule the person at the machine (the same rule the
        // role flags follow).
        let typed = expand(
            &[
                "--config",
                "z.json5",
                "--peer",
                "tcp/127.0.0.1:0",
                "--connect-retry",
                "10,10,1",
            ],
            file,
        )
        .unwrap();
        assert!(!typed.added.iter().any(|a| a == "--connect-retry"));
    }

    /// R311y849 — the same drop-in question asked of R311y846's key, because
    /// the two share a shape: a precondition on a role the FILE can supply.
    ///
    /// This one matters more than the schedule it was found beside.
    /// `scouting/multicast/listen` is what makes a wz node FINDABLE by a stock
    /// zenoh network, and the invocation an operator performs when replacing a
    /// zenoh node is `wz-ap-demo --config their.json5` with no role typed. If
    /// the flag is withheld there, the capability R311y846 built is reachable
    /// only by someone who already knows to type `--peer --scout-listen` — which
    /// is not a drop-in, it is a rewrite of the deployment.
    #[test]
    #[cfg(all(feature = "scouting-responder", feature = "routing-peer"))]
    fn being_findable_survives_a_config_that_supplies_the_role_itself() {
        let file = r#"{ mode: "peer",
             listen: { endpoints: ["tcp/0.0.0.0:7447"] },
             connect: { endpoints: ["tcp/r:7447"] },
             scouting: { multicast: { enabled: true, listen: true } } }"#;

        let drop_in = expand(&["--config", "z.json5"], file).unwrap();
        assert!(
            drop_in.added.iter().any(|a| a == "--peer"),
            "the file supplies the role: {:?}",
            drop_in.added
        );
        assert!(
            drop_in.added.iter().any(|a| a == "--scout-listen"),
            "a config-only drop-in must still answer Scouts, or the node stays \
             invisible to the network it is replacing a member of: {:?}",
            drop_in.added
        );
    }

    /// R2089 (open-debt item 222) — the same question asked of the ROUTER, which
    /// is the role a stock client's `autoconnect` default looks for.
    ///
    /// PROBED before it was fixed, and the reading is why this test exists: the
    /// invocation below expanded to `argv += []` while the binary REPORTED
    /// `scouting/multicast/listen` as APPLIED. A key that is announced applied
    /// and reaches no flag is worse than one that is announced ignored — the
    /// operator has been told the opposite of what happened.
    ///
    /// The negative arm is in the same test on purpose: a run mode that hosts no
    /// responder must not receive the flag, or the expansion would hand the
    /// binary an argument it exits(2) on, which is the failure R311y844 measured
    /// and this file's whole `usable` discipline exists to prevent. Until R2886
    /// the control was the star `--router`; that mode is gone (`--router` is now
    /// `--router-hat`, which IS a responder host), so the control is the
    /// single-session acceptor, which answers no scouts.
    #[test]
    #[cfg(all(feature = "scouting-responder", feature = "router-hat-router"))]
    fn a_router_hat_told_to_be_findable_by_a_file_gets_the_flag() {
        let file = r#"{ scouting: { multicast: { enabled: true, listen: true } } }"#;

        let drop_in = expand(
            &["--router-hat", "tcp/127.0.0.1:0", "--config", "z.json5"],
            file,
        )
        .unwrap();
        assert!(
            drop_in.added.iter().any(|a| a == "--scout-listen"),
            "a ROUTER told by its file to be findable must answer Scouts; the \
             role every unconfigured client asks for is the one that cannot \
             afford to be silent: {:?}",
            drop_in.added
        );

        // THE CONTROL: a single-session acceptor is not the responder's host.
        let acceptor = expand(
            &["--listen", "tcp/127.0.0.1:0", "--config", "z.json5"],
            file,
        )
        .unwrap();
        assert!(
            !acceptor.added.iter().any(|a| a == "--scout-listen"),
            "--listen hosts no responder and exits(2) on the flag, so the \
             expansion must withhold it: {:?}",
            acceptor.added
        );
    }

    /// R2091 (open-debt item 508) — ONE stock zenoh router file, and nothing
    /// else on the command line, becomes a wz node in the ROUTER role that
    /// answers Scouts.
    ///
    /// This is the invocation an operator performs when they drop wz in where a
    /// zenohd was: `wz-ap-demo --config their.json5`. Before this round it
    /// expanded to `["--router", <ep>]` — a run-mode that announces
    /// `WhatAmI::Peer` on the wire (`demo_session_init_params`) and spawns no
    /// responder — so the file that deploys a router produced a node in the
    /// wrong role that nothing could find. R2089 had already made the ROUTER
    /// answer Scouts; what was missing is that no FILE could select it.
    ///
    /// The peer row is the CONTROL and it is in the same test: it shares every
    /// key with the router row and differs in the one word `mode`, so an
    /// expansion that emitted `--router-hat` for everything, or `--scout-listen`
    /// for everything, fails one of the two. The client row is the second
    /// control, and with its silent twin (`listen: false`) it keeps
    /// `--scout-listen` from being read as unconditional: a client answers
    /// Scouts when its file asks and not otherwise.
    #[test]
    #[cfg(all(
        feature = "scouting-responder",
        feature = "routing-peer",
        feature = "router-hat-router"
    ))]
    fn a_stock_router_config_on_its_own_becomes_a_findable_router() {
        fn file(mode: &str, endpoints: &str) -> String {
            format!(
                r#"{{ mode: "{mode}", {endpoints},
                   scouting: {{ multicast: {{ enabled: true, listen: true,
                                            address: "224.0.0.99:7999" }} }} }}"#
            )
        }
        const LISTENS: &str = r#"listen: { endpoints: ["tcp/127.0.0.1:0"] }"#;
        const DIALS: &str = r#"connect: { endpoints: ["tcp/r:7447"] }"#;

        let router = expand(&["--config", "z.json5"], &file("router", LISTENS)).unwrap();
        assert_eq!(
            router.added[..2],
            argv(&["--router-hat", "tcp/127.0.0.1:0"])[..],
            "a `mode: \"router\"` file must select wz's ROUTER run-mode, which \
             is the only one that announces WhatAmI::Router: {:?}",
            router.added
        );
        assert!(
            !router.added.iter().any(|a| a == "--router"),
            "the expansion runs AFTER `main` canonicalises `--router` (R2886), so \
             an expanded `--router` would reach no run-mode at all: {:?}",
            router.added
        );
        for flag in ["--scout-listen", "--scout-addr"] {
            assert!(
                router.added.iter().any(|a| a == flag),
                "a router told by its file to be findable must join the group \
                 it names ({flag} missing): {:?}",
                router.added
            );
        }

        // CONTROL 1 — the same document, one word different. A peer is findable
        // too, and it must NOT be reached through the router's flag.
        //
        // R2091b (open-debt item 511) — this control used to assert `--listen`,
        // and that assertion was the DEFECT written down: a `mode: "peer"`
        // document with no connect list selected the one-shot acceptor, which
        // answers no Scouts. It selects the peer mesh now, so the control also
        // carries item 511's own claim.
        let peer = expand(&["--config", "z.json5"], &file("peer", LISTENS)).unwrap();
        assert_eq!(
            peer.added[..2],
            argv(&["--peer", "tcp/127.0.0.1:0"])[..],
            "a `mode: \"peer\"` document selects the peer mesh, not the one-shot \
             acceptor: {:?}",
            peer.added
        );
        assert!(
            peer.added.iter().any(|a| a == "--scout-listen"),
            "and it is findable, which the acceptor never was: {:?}",
            peer.added
        );
        assert!(
            !peer.added.iter().any(|a| a == "--router-hat"),
            "only `mode: \"router\"` selects the router run-mode: {:?}",
            peer.added
        );

        // CONTROL 2 — a client answers Scouts as a stock client does (its
        // `scouting/multicast/listen` defaults to true), so the file's
        // `listen: true` reaches `--scout-listen` and the group it names.
        let client = expand(&["--config", "z.json5"], &file("client", DIALS)).unwrap();
        assert_eq!(client.added[..2], argv(&["--connect", "tcp/r:7447"])[..]);
        for flag in ["--scout-listen", "--scout-addr", "224.0.0.99:7999"] {
            assert!(
                client.added.iter().any(|a| a == flag),
                "a client told by its file to be findable must join the group \
                 it names ({flag} missing): {:?}",
                client.added
            );
        }
        assert!(
            client.applied().contains(&"scouting/multicast/listen"),
            "a client answers Scouts, so its file's `listen: true` reached a \
             flag and must be reported applied: {:?}",
            client.applied()
        );
        // CONTROL 3 — the client row is not the flag for everything: a document
        // that does not ask for the answer expands to nothing of it.
        let silent = expand(
            &["--config", "z.json5"],
            r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] },
                 scouting: { multicast: { listen: false } } }"#,
        )
        .unwrap();
        assert_eq!(
            silent.added,
            with_daemon_admin(&["--connect", "tcp/r:7447"])
        );
    }

    /// A flag the operator typed is not reported withheld because the run-mode
    /// would not have received it from the file: the file asks for it, the
    /// command line already carries it, and the node answers. Reported as
    /// withheld, a node that answers Scouts was said not to.
    ///
    /// The control is the same run without the typed flag, which is withheld.
    #[test]
    #[cfg(feature = "scouting-responder")]
    fn a_scout_listen_already_typed_is_not_reported_withheld() {
        let file = r#"{ scouting: { multicast: { listen: true } } }"#;
        let verdict = |exp: &StockConfigExpansion| {
            exp.effects
                .iter()
                .find(|(k, _)| *k == "scouting/multicast/listen")
                .map(|(_, e)| *e)
        };

        let typed = expand(
            &[
                "--listen",
                "tcp/127.0.0.1:0",
                "--scout-listen",
                "--config",
                "z.json5",
            ],
            file,
        )
        .unwrap();
        assert_eq!(
            verdict(&typed),
            Some(KeyEffect::AlreadyOnTheCommandLine),
            "{:?}",
            typed.effects
        );
        assert!(
            !typed.added.iter().any(|a| a == "--scout-listen"),
            "the flag is already typed and must not be added again: {:?}",
            typed.added
        );

        let untyped = expand(
            &["--listen", "tcp/127.0.0.1:0", "--config", "z.json5"],
            file,
        )
        .unwrap();
        assert!(
            matches!(verdict(&untyped), Some(KeyEffect::WithheldFromThisRun(_))),
            "{:?}",
            untyped.effects
        );
    }

    /// R2091b (open-debt item 511) — THE RUN-MODE IS THE ROLE THE FILE NAMES,
    /// NOT THE SHAPE OF ITS ENDPOINT LISTS.
    ///
    /// Three ordinary stock documents used to come up as something they did not
    /// say, and each was measured against a REAL zenohd before it was written
    /// here — the claim is a DIVERGENCE between two implementations, and one
    /// implementation cannot adjudicate that on its own:
    ///
    /// | the document | a real zenohd | wz, before this round |
    /// |---|---|---|
    /// | `peer` + listen | binds it and is findable | `--listen`, the one-shot acceptor |
    /// | `router` + connect, no listen | binds port 7447 as a ROUTER | `--connect`, a CLIENT |
    /// | `client` + listen | binds it before it dials (`fn start_client`); the live reading named no locator, as zenohd names no loopback one | bound the endpoint and dialled nothing |
    ///
    /// The rows are each other's controls, which is why they are one test. Each
    /// differs from a neighbour in ONE word, so an expansion that answered a
    /// single run-mode for everything fails a row; the two default rows differ
    /// in which default they get, so one that hardcoded either address fails the
    /// other; and the empty-list row fails anything that materialises a default
    /// unconditionally.
    #[test]
    fn the_run_mode_is_the_role_the_file_names_not_the_shape_of_its_endpoints() {
        const L: &str = "tcp/127.0.0.1:7447";
        const C: &str = "tcp/r:7447";

        for (what, file, want) in [
            // ITEM 511 (a). A peer with no connect list is still a peer.
            (
                "peer + listen",
                format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{L}"] }} }}"#),
                vec!["--peer", L],
            ),
            // ITEM 511 (b). A router that names no listen binds what a stock
            // router binds, and stays a ROUTER.
            (
                "router + connect",
                format!(r#"{{ mode: "router", connect: {{ endpoints: ["{C}"] }} }}"#),
                vec!["--router-hat", "tcp/[::]:7447", "--connect", C],
            ),
            // The control for that default: a different mode gets a DIFFERENT
            // address, so an expansion carrying one constant fails here.
            (
                "peer + connect",
                format!(r#"{{ mode: "peer", connect: {{ endpoints: ["{C}"] }} }}"#),
                vec!["--peer", "tcp/[::]:0", "--connect", C],
            ),
            // The control for materialising it at all: a NAMED empty list is
            // upstream's own way of saying "bind nothing", and wz has no
            // run-mode that binds nothing.
            (
                "peer + an empty listen list",
                String::from(r#"{ mode: "peer", listen: { endpoints: [] } }"#),
                vec![],
            ),
            // ITEM 511 (c), as the source has it: a client binds its listen
            // endpoints and dials its router (`fn start_client`), so the pair
            // selects the client node, which keeps both.
            (
                "client + listen + connect",
                format!(
                    r#"{{ mode: "client", listen: {{ endpoints: ["{L}"] }},
                          connect: {{ endpoints: ["{C}"] }} }}"#
                ),
                vec!["--client-node", L, "--connect", C],
            ),
            // A client that names nothing to dial runs no node here: upstream's
            // would scout for its router, and this expansion emits no scouting run.
            (
                "client + listen",
                format!(r#"{{ mode: "client", listen: {{ endpoints: ["{L}"] }} }}"#),
                vec![],
            ),
            // Its control: the same mode with something it CAN act on, so the
            // row above does not read as "a client reaches nothing whatever it
            // says".
            (
                "client + connect",
                format!(r#"{{ mode: "client", connect: {{ endpoints: ["{C}"] }} }}"#),
                vec!["--connect", C],
            ),
        ] {
            let out = expand(&["--config", "z.json5"], &file)
                .unwrap_or_else(|e| panic!("{what}: the fixture is not readable: {e}"));
            assert_eq!(out.added, with_daemon_admin(&want), "{what}: {file}");
        }

        // A client that listens and dials keeps both: its mode, its listen list and
        // its connect list are each applied, by the client node.
        let client_node = expand(
            &["--config", "z.json5"],
            &format!(
                r#"{{ mode: "client", listen: {{ endpoints: ["{L}"] }},
                      connect: {{ endpoints: ["{C}"] }} }}"#
            ),
        )
        .unwrap();
        for key in ["mode", "listen/endpoints", "connect/endpoints"] {
            assert!(
                client_node.applied().contains(&key),
                "{key}: {:?}",
                client_node.applied()
            );
        }

        // AND THE REPORT AGREES WITH THE ARGV, on the row where the two used to
        // disagree most: a client's listen endpoint reaches nothing, and saying
        // so is the difference between an operator who knows their file did not
        // take effect and one who does not.
        let client = expand(
            &["--config", "z.json5"],
            &format!(r#"{{ mode: "client", listen: {{ endpoints: ["{L}"] }} }}"#),
        )
        .unwrap();
        assert!(
            !client.applied().contains(&"listen/endpoints"),
            "{:?}",
            client.applied()
        );
        assert!(
            client.read_but_not_applied_with_reasons().iter().any(|l| l
                .contains("listen/endpoints (a client with nothing to dial runs no node here)")),
            "{:?}",
            client.read_but_not_applied_with_reasons()
        );
        // The CONTROL for that verdict, in the same test: one word different,
        // and the same endpoint is applied.
        let peer = expand(
            &["--config", "z.json5"],
            &format!(r#"{{ mode: "peer", listen: {{ endpoints: ["{L}"] }} }}"#),
        )
        .unwrap();
        assert!(
            peer.applied().contains(&"listen/endpoints") && peer.applied().contains(&"mode"),
            "{:?}",
            peer.applied()
        );
    }

    /// R2091 (open-debt item 508) — A KEY WHOSE FLAG THIS RUN WITHHELD IS NOT
    /// REPORTED APPLIED.
    ///
    /// Measured before this round, on a real binary and a real file: an
    /// invocation whose `argv +=` line was `["--listen", "tcp/127.0.0.1:0"]` and
    /// nothing more printed `APPLIED [… "scouting/multicast/address",
    /// "scouting/multicast/listen", "queries_default_timeout", …]`. The report
    /// was derived from a per-BUILD list of keys with no sink, so every key
    /// withheld for an INVOCATION reason was counted as applied.
    ///
    /// The control is the same three keys in the same test, in an invocation
    /// that MEETS their preconditions. Without it this test would pass against a
    /// report that called nothing applied, which is the opposite lie.
    #[test]
    #[cfg(all(feature = "scouting-responder", feature = "routing-peer"))]
    fn a_key_whose_flag_this_run_withholds_is_not_reported_as_applied() {
        const WITHHELD_KEYS: [&str; 3] = [
            "scouting/multicast/listen",
            "scouting/multicast/address",
            "queries_default_timeout",
        ];
        fn body(mode: &str, endpoints: &str) -> String {
            format!(
                r#"{{ mode: "{mode}", {endpoints},
                   queries_default_timeout: 12000,
                   scouting: {{ multicast: {{ listen: true,
                                            address: "224.0.0.99:7999" }} }} }}"#
            )
        }

        // A single-session ACCEPTOR (`--listen`): it hosts no responder, and the
        // command line has no `--query` for the timeout to qualify.
        //
        // R2091b (open-debt item 511) — this fixture used to be a `mode: "peer"`
        // document with only a listen endpoint, and that shape no longer
        // withholds anything: it selects the peer mesh now, which answers. It
        // then became a `mode: "client"` document, and a client answers Scouts
        // now too (it carries `--scout-listen`), so the fixture moved again to
        // the one run that still hosts no responder. What is measured is
        // unchanged: "a key whose flag this run withholds is not called applied".
        let withheld = expand(
            &["--listen", "tcp/127.0.0.1:0", "--config", "z.json5"],
            r#"{ queries_default_timeout: 12000,
                 scouting: { multicast: { listen: true, address: "224.0.0.99:7999" } } }"#,
        )
        .unwrap();
        for flag in ["--scout-listen", "--scout-addr", "--query-timeout-ms"] {
            assert!(
                !withheld.added.iter().any(|a| a == flag),
                "the fixture is not measuring a withheld flag any more: {:?}",
                withheld.added
            );
        }
        let reasons = withheld.read_but_not_applied_with_reasons();
        for key in WITHHELD_KEYS {
            assert!(
                !withheld.applied().contains(&key),
                "{key} reached no flag and was reported applied: {:?}",
                withheld.applied()
            );
            let named = reasons
                .iter()
                .find(|line| line.starts_with(&format!("{key} (")))
                .unwrap_or_else(|| panic!("{key} is in neither half: {reasons:?}"));
            assert!(
                !named.contains(UNRECORDED_VERDICT),
                "{named}: a key with no verdict is a site that did not speak"
            );
        }

        // THE CONTROL. Same three keys, same document shape; one word of `mode`
        // different, plus the `--query` the timeout needs. A PEER hosts the
        // responder, so all three reach a flag.
        let met = expand(
            &["--config", "z.json5", "--query", "demo/**"],
            &body("peer", r#"connect: { endpoints: ["tcp/r:7447"] }"#),
        )
        .unwrap();
        for key in WITHHELD_KEYS {
            assert!(
                met.applied().contains(&key),
                "{key}: the control must reach a flag, or the assertions above \
                 are measuring a report that calls nothing applied: {:?} / {:?}",
                met.applied(),
                met.added
            );
        }
    }

    /// R2091 (open-debt item 508) — every honoured key the document names gets a
    /// verdict from the site that decides its flag, and the BUILD axis is the
    /// one `config_keys_the_demo_drops()` states.
    ///
    /// Both directions, because either alone is satisfiable by a bug: a key in
    /// the drop list with no site would report `applied` (the pre-round defect),
    /// and a site that answered `NoSinkInThisBuild` for a key not in the list
    /// would put the two lists back into the drift this binding exists to end.
    #[test]
    fn every_key_this_build_drops_is_told_so_by_the_site_that_decides_it() {
        let dropped = config_keys_the_demo_drops();
        for (key, _control, variant) in honoured_key_fixtures() {
            // Refused by the reader in a build without the key's capability, before any site
            // decides it; the coverage test above holds that refusal.
            if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
                continue;
            }
            let exp = expand_as_a_build_with_every_link(cli_for(key), variant)
                .unwrap_or_else(|e| panic!("{key}: the variant config is not readable: {e}"));
            let effect = exp
                .effects
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, e)| *e)
                .unwrap_or_else(|| {
                    panic!("{key}: no decision site spoke for it ({:?})", exp.effects)
                });
            if dropped.contains(&key) {
                assert_eq!(effect, KeyEffect::NoSinkInThisBuild, "{key}");
            } else {
                assert_ne!(
                    effect,
                    KeyEffect::NoSinkInThisBuild,
                    "{key}: reported as having no sink while not in \
                     config_keys_the_demo_drops()"
                );
            }

            // And the two halves of the report partition `named` — no key is
            // dropped from both, and none is claimed by both.
            let mut both = exp.applied();
            both.extend(exp.read_but_not_applied());
            both.sort_unstable();
            let mut named = exp.named.clone();
            named.sort_unstable();
            assert_eq!(
                both, named,
                "{key}: the report's halves are not a partition"
            );
            for line in exp.read_but_not_applied_with_reasons() {
                assert!(!line.contains(UNRECORDED_VERDICT), "{key}: {line}");
            }
        }
    }

    /// R311y843 — the config's two WIRE values, followed from the file all the
    /// way to the parameters the node announces.
    ///
    /// The census gate above only shows that the argv CHANGED, and a flag this
    /// binary does not parse would satisfy it while the wire stayed exactly
    /// where it was — a green that measures the expansion talking to itself.
    /// This is the other half: the expanded argv is read back through
    /// [`TransportTuning::from_argv`], the read `main` makes (`from_argv_under`) under the
    /// demo's own snapshot, and
    /// the params [`demo_session_init_params`] builds from it carry the
    /// operator's numbers rather than the demo's.
    ///
    /// `effective_batch_size()` rather than the field: that accessor is what
    /// `handshake_encode::encode_init` writes into the InitSyn
    /// (`crates/wz-session-core/src/handshake_encode.rs:106`), so it is the
    /// value the PEER is told. The last hop from these params to the bytes is
    /// wz-session-core's own gate; the hop this round added is the one here.
    #[test]
    fn the_batch_size_and_lease_a_config_names_reach_the_params_the_node_announces() {
        // R2925 — the queue sizes and congestion waits ride the same join.
        let exp = expand(
            &["--config", "z.json5"],
            r#"{ mode: "client",
                 connect: { endpoints: ["tcp/r:7447"] },
                 transport: { link: { tx: { batch_size: 4096, lease: 3000,
                   queue: { size: { real_time: 5, data: 7 },
                            congestion_control: { drop: { wait_before_drop: 2500,
                                                          max_wait_before_drop_fragments: 40000 },
                                                  block: { wait_before_close: 7000000 } },
                            batching: { enabled: false, time_limit: 5 },
                            allocation: { mode: "init" } } },
                                   rx: { max_message_size: 65536 } } } }"#,
        )
        .unwrap();
        assert!(
            exp.added.contains(&String::from("--batch-size"))
                && exp.added.contains(&String::from("--lease-ms")),
            "added = {:?}",
            exp.added
        );

        let tuned = TransportTuning::from_argv(&exp.argv).expect("the expansion is parseable");
        let params = demo_session_init_params(NodeKind::Initiator, vec![0x0a], &tuned)
            .expect("OS entropy for the cookie signing key");
        assert_eq!(params.effective_batch_size(), 4096);
        assert_eq!(params.lease_ms, 3000);
        let mut sizes = [2; 8];
        sizes[1] = 5;
        sizes[5] = 7;
        assert_eq!(
            params.tx_queue,
            wz::runtime_tokio::session_glue::TxQueueConf {
                sizes,
                wait_before_drop_us: 2_500,
                max_wait_before_drop_fragments_us: 40_000,
                wait_before_close_us: 7_000_000,
                batching: false,
                batching_time_limit_us: 5_000,
                allocation: wz::runtime_tokio::session_glue::QueueAllocation::Init,
                ..wz::runtime_tokio::session_glue::TxQueueConf::of_snapshot(
                    &resolve_policy(),
                    &wz::runtime_tokio::limits::SessionLimits::BUILD
                )
            },
            "the file's queue section reaches the session the node opens"
        );
        assert_eq!(
            params.link_rx.max_message_size, 65_536,
            "the file's rx bound reaches the session the node opens"
        );

        // CONTROL, in the same test: a node started WITHOUT the file announces
        // the demo's own pair, so the two assertions above cannot be passing on
        // a coincidence between the fixture and the default.
        let bare = demo_session_init_params(
            NodeKind::Initiator,
            vec![0x0a],
            &TransportTuning::from_argv(&argv(&["--connect", "tcp/r:7447"])).unwrap(),
        )
        .expect("OS entropy for the cookie signing key");
        assert_eq!(bare.effective_batch_size(), 65535);
        assert_eq!(bare.lease_ms, 10_000);
        assert_eq!(
            bare.tx_queue,
            wz::runtime_tokio::session_glue::TxQueueConf::of_snapshot(
                &resolve_policy(),
                &wz::runtime_tokio::limits::SessionLimits::BUILD
            )
        );
        assert_eq!(
            bare.link_rx,
            wz::runtime_tokio::session_glue::LinkRxConf::default()
        );
    }

    /// The width of the sequence numbers a config names is the one the node offers: the file
    /// reaches `--sn-resolution`, the flag reaches the session's parameters, and those are what
    /// the InitSyn's `sn_res` byte carries (`an_initsyn_offers_each_width_its_params_carry` in
    /// the runtime). Against a stock zenoh peer, which offers 32 bits, the smaller is the 16 the
    /// file asked for.
    #[test]
    fn the_width_a_config_names_reaches_the_init_the_node_sends() {
        use wz::runtime_tokio::policy::{SessionPolicy, SnResolution};
        use wz::runtime_tokio::session_glue::PeerInitCaps;
        let exp = expand(
            &["--config", "z.json5"],
            r#"{ mode: "client",
                 connect: { endpoints: ["tcp/r:7447"] },
                 transport: { link: { tx: { sequence_number_resolution: "16bit" } } } }"#,
        )
        .unwrap();
        assert!(
            exp.added.contains(&String::from("--sn-resolution")),
            "added = {:?}",
            exp.added
        );
        let tuned = TransportTuning::from_argv(&exp.argv).expect("the expansion is parseable");
        assert_eq!(tuned.sn_resolution, SnResolution::Bits16);
        let params = demo_session_init_params(NodeKind::Initiator, vec![0x0a], &tuned)
            .expect("OS entropy for the cookie signing key");
        assert_eq!(params.seq_num_res, SnResolution::Bits16);
        let stock_peer = PeerInitCaps {
            seq_num_res: SnResolution::Bits32.wire_code(),
            req_id_res: 2,
            batch_size: 65535,
        };
        assert_eq!(
            PeerInitCaps::negotiated_seq_num_res(params.seq_num_res.wire_code(), Some(stock_peer)),
            SnResolution::Bits16.wire_code(),
            "the session settles on the width the file offered"
        );

        // CONTROL: without the key the node offers the build's width, so the 16 above is the
        // file's.
        let bare = TransportTuning::from_argv(&argv(&["--connect", "tcp/r:7447"])).unwrap();
        assert_eq!(
            bare.sn_resolution,
            SessionPolicy::from_build().sn_resolution()
        );

        // A width zenoh has no name for is refused by the flag, not offered as some other one.
        let refused = TransportTuning::from_argv(&argv(&["--sn-resolution", "12bit"])).unwrap_err();
        assert!(refused.contains("--sn-resolution"), "{refused}");
    }

    /// `transport/link/rx/buffer_size` reaches the session the node opens through
    /// `--rx-buffer-size`, read back the way `main` reads it; a build with no
    /// per-link pool refuses the file by the key instead.
    #[test]
    fn the_rx_buffer_size_a_config_names_reaches_the_params_the_node_opens_with() {
        let key = "transport/link/rx/buffer_size";
        let file = r#"{ mode: "client", connect: { endpoints: ["tcp/r:7447"] },
                        transport: { link: { rx: { buffer_size: 262140 } } } }"#;
        if !wz::runtime_tokio::zenoh_config::config_key_in_build(key) {
            let refused = expand(&["--config", "z.json5"], file)
                .expect_err("a build with no per-link pool refuses the key");
            assert!(refused.contains(key), "{refused}");
            return;
        }
        let exp = expand(&["--config", "z.json5"], file).expect("a valid file");
        assert!(
            exp.added.contains(&String::from("--rx-buffer-size")),
            "added = {:?}",
            exp.added
        );
        let tuned = TransportTuning::from_argv(&exp.argv).expect("the expansion is parseable");
        let params = demo_session_init_params(NodeKind::Initiator, vec![0x0a], &tuned)
            .expect("OS entropy for the cookie signing key");
        assert_eq!(params.link_rx.buffer_size, 262_140);
    }

    /// A demo session is refused a zid the INIT cannot carry, or one that is all zero, where its
    /// parameters are made, and opened on one of one or sixteen bytes.
    #[test]
    fn a_session_is_refused_a_zid_of_no_bytes_seventeen_or_zero() {
        let tuning = TransportTuning::default();
        for refused in [vec![], vec![0x0a; 17], vec![0; 4]] {
            let err = demo_session_init_params(NodeKind::Initiator, refused, &tuning)
                .expect_err("a zid outside 1..=16 bytes opens no session");
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        }
        for accepted in [vec![0x0a], vec![0x0b; 16]] {
            let params = demo_session_init_params(NodeKind::Initiator, accepted.clone(), &tuning)
                .expect("OS entropy for the cookie signing key");
            assert_eq!(params.zid.as_slice(), accepted.as_slice());
        }
    }

    /// The exact argv the adminspace block and the compression flag produce.
    ///
    /// The census gate is a DIFFERENCE test and would accept any change at all;
    /// this pins which flags, because zenoh's one `permissions.write` has to
    /// become both of wz's — hosting the write subscriber and permitting the
    /// write — and either alone is a node that does not do what the file says.
    #[test]
    fn the_adminspace_block_and_compression_expand_to_the_flags_that_carry_them() {
        let out = expand(
            &["--config", "z.json5"],
            r#"{ mode: "peer", listen: { endpoints: ["tcp/0.0.0.0:7447"] },
                 transport: { unicast: { compression: { enabled: true } } },
                 adminspace: { enabled: true,
                               permissions: { read: false, write: true } } }"#,
        )
        .unwrap();
        assert_eq!(
            out.added,
            argv(&[
                "--peer",
                "tcp/0.0.0.0:7447",
                "--compression",
                "--config-queryable",
                "--no-admin-read",
                "--config-writable",
                "--config-write-permit",
            ])
        );
    }

    /// A document that names NO `mode` is read as zenohd reads it, a router,
    /// and is reported as naming none, with the library's reading of the same
    /// silence beside it.
    ///
    /// R2109 (open-debt item 514). Without the line the word `mode` appears
    /// NOWHERE in the report, because every other partition enumerates keys
    /// the file wrote, and the role the silence selected sits only on the
    /// `argv +=` line.
    ///
    /// Both roles are asserted from the CONSTANTS rather than from the literals
    /// `peer` / `router`. The values themselves are graded against upstream by
    /// the Layer Z leg that hands the same silence to a real zenohd; restating
    /// them here would put a second, unoracled pin on the same fact.
    #[test]
    fn a_document_that_names_no_mode_reports_both_readings_of_its_silence() {
        use wz::runtime_tokio::zenoh_config::{
            ConfigReading, DAEMON_DEFAULT_MODE, LIBRARY_DEFAULT_MODE,
        };

        let silent = expand(
            &["--config", "z.json5"],
            r#"{ listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
        )
        .unwrap();
        assert!(
            !silent.named.contains(&"mode"),
            "the fixture names the key, so there is no silence here to report: {:?}",
            silent.named
        );
        assert_eq!(silent.mode, DAEMON_DEFAULT_MODE);
        assert_eq!(
            silent.added.get(..2),
            Some(&argv(&["--router-hat", "tcp/0.0.0.0:7447"])[..]),
            "a silent mode selects the router run-mode: {:?}",
            silent.added
        );
        let unstated = silent
            .mode_unstated
            .expect("a document that names no `mode` left it unstated");
        assert_eq!(unstated.read_as, silent.mode);
        assert_eq!(unstated.reading, ConfigReading::Daemon);
        assert_eq!(unstated.a_library_reads, LIBRARY_DEFAULT_MODE);
        assert_eq!(unstated.a_daemon_reads, DAEMON_DEFAULT_MODE);
        // The sentence, not just the struct: this is what `main` prints, and a
        // pair of roles nobody rendered tells an operator nothing.
        let said = unstated.to_string();
        for role in [LIBRARY_DEFAULT_MODE.to_str(), DAEMON_DEFAULT_MODE.to_str()] {
            assert!(
                said.contains(role),
                "the sentence never names `{role}`: {said}"
            );
        }
        assert!(said.contains("daemon"), "{said}");

        // CONTROL: the same file with the key NAMED reports no silence. Without
        // it a field that was unconditionally `Some` would pass everything
        // above and put the line on every run of this binary.
        let named = expand(
            &["--config", "z.json5"],
            r#"{ mode: "router", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#,
        )
        .unwrap();
        assert_eq!(
            named.mode, silent.mode,
            "the two fixtures must differ only in \
                    whether the key is WRITTEN, so the control cannot pass by \
                    selecting a different run-mode"
        );
        assert!(named.mode_unstated.is_none(), "{:?}", named.mode_unstated);
    }

    /// A value the operator mistyped is refused rather than rounded down to the
    /// demo's own — announcing a lease nobody asked for is the failure this
    /// round removes, and doing it after a parse error would be the same
    /// failure wearing a diagnostic.
    #[test]
    fn an_unreadable_wire_value_is_an_error_rather_than_a_silent_default() {
        for (cli, needle) in [
            (vec!["--batch-size", "70000"], "--batch-size expects"),
            (vec!["--batch-size", "0"], "zero-byte TX batch"),
            (vec!["--lease-ms", "3s"], "--lease-ms expects"),
            (vec!["--lease-ms", "0"], "already expired"),
            // R2925 — upstream's queue sizes are `1..=16`: both edges refused.
            (vec!["--tx-queue-size-data", "0"], "1..=16"),
            (vec!["--tx-queue-size-real-time", "17"], "1..=16"),
            (
                vec!["--wait-before-drop-us", "1ms"],
                "--wait-before-drop-us expects",
            ),
            (
                vec!["--wait-before-close-us", "-1"],
                "--wait-before-close-us expects",
            ),
            (vec!["--tx-batching", "off"], "--tx-batching expects"),
            (
                vec!["--tx-batching-time-limit-ms", "1.5"],
                "--tx-batching-time-limit-ms expects",
            ),
            (
                vec!["--tx-queue-allocation", "eager"],
                "--tx-queue-allocation expects",
            ),
            (
                vec!["--open-timeout-ms", "10s"],
                "--open-timeout-ms expects",
            ),
        ] {
            let err = TransportTuning::from_argv(&argv(&cli))
                .expect_err("a value outside the type is not a tuning");
            assert!(err.contains(needle), "{cli:?} -> {err}");
        }
        assert_eq!(
            TransportTuning::from_argv(&argv(&["--listen", "tcp/a:1"])).unwrap(),
            TransportTuning::default()
        );
        // R2925 — and a readable one reaches the tuning at its own priority.
        let tuned = TransportTuning::from_argv(&argv(&[
            "--tx-queue-size-background",
            "9",
            "--wait-before-drop-us",
            "2500",
            "--max-wait-before-drop-fragments-us",
            "40000",
            "--wait-before-close-us",
            "7000000",
        ]))
        .unwrap();
        let mut sizes = [2; 8];
        sizes[7] = 9;
        assert_eq!(
            tuned.tx_queue,
            wz::runtime_tokio::session_glue::TxQueueConf {
                sizes,
                wait_before_drop_us: 2_500,
                max_wait_before_drop_fragments_us: 40_000,
                wait_before_close_us: 7_000_000,
                ..wz::runtime_tokio::session_glue::TxQueueConf::of_snapshot(
                    &resolve_policy(),
                    &wz::runtime_tokio::limits::SessionLimits::BUILD
                )
            }
        );
    }

    /// EVERY honoured key is classified by what proves its EFFECT, and the three
    /// classes partition the surface.
    ///
    /// R2083 (open-debt item 220) — 220's complaint is that the config oracle
    /// compares VALUES: it shows wz read what zenoh read, and says nothing about
    /// wz doing it. It named the gap in prose — "the remaining ten have no
    /// chain" — and prose cannot be re-measured. This makes it a per-key fact:
    ///
    /// * `wire` — a leg reads the value back off a frame the node WROTE
    ///   (`CONFIG_KEYS_PROVEN_ON_THE_WIRE`, driven by the wire sweep in
    ///   `wz_reads_a_stock_zenohd_config`)
    /// * `no sink` — this build has nothing to expand into, and says so
    ///   (`config_keys_the_demo_drops`, already gated)
    /// * `argv only` — the expansion is witnessed and nothing past it is
    ///
    /// ⛔ The third class is 220 itself, and this test does NOT shrink it — it
    /// counts it. A key moving from `argv only` to `wire` is the work; a key
    /// appearing in neither of the first two without anyone noticing is what
    /// this partition makes impossible.
    #[test]
    fn every_honoured_key_is_classified_by_what_proves_its_effect() {
        let no_sink = config_keys_the_demo_drops();

        // R2202 (open-debt item 220) — the two lists describe DIFFERENT BUILDS,
        // and this round is where a key finally made that visible.
        //
        // This assertion used to be a DISJOINTNESS one, on the reasoning that "a
        // key with no sink here cannot also be one a frame carries". That premise
        // was only accidentally true. `config_keys_the_demo_drops` answers per
        // `cfg!(feature = ..)` — what THIS build can expand into — while
        // `CONFIG_KEYS_PROVEN_ON_THE_WIRE` is a plain const stating what the wire
        // LEG read, and that leg runs on the lane's build rather than on this one.
        // `transport/multicast/qos/enabled` is the first key where the two
        // disagree honestly: `--multicast-qos` exits(2) without `transport-qos`,
        // so a narrow build MUST drop it, while the lane's build broadcasts a JOIN
        // whose qos extension the leg reads out of the datagram.
        //
        // So the overlap is a legitimate state, and the rule is which side wins
        // HERE: a key this build cannot even expand into is not evidence of
        // anything on a wire this build never writes, so `no sink` decides it and
        // the wire claim stays the lane's. Nothing is waved through — the key is
        // still classified, still counted, and still exhaustively partitioned
        // below.
        //
        // ⛔ The removal is NOT an unchecked exemption, and it is not checked
        // HERE either, because this test cannot see the lane's feature set. A
        // DIFFERENT derivation judges it: `scripts/lib/config_key_fixture_gate.py`
        // reads the drop guards out of this file and the demo build line out of
        // `run-ci.sh`, and reds when a wire-proven key's enabling feature is
        // missing from the lane that claims to have read it.
        let (wire, deferred): (Vec<&str>, Vec<&str>) = CONFIG_KEYS_PROVEN_ON_THE_WIRE
            .iter()
            .copied()
            .partition(|k| !no_sink.contains(k));
        // PRINTED, never silent: a build that judges fewer wire keys than the
        // list claims should say which ones and why, the same way the class
        // tallies below are printed rather than asserted.
        if !deferred.is_empty() {
            eprintln!(
                "config-effect wire deferred to `no sink` in this build ({}): {deferred:?}",
                deferred.len()
            );
        }

        // R2230 (open-debt items 579 / 582) — BOTH honoured lists, on both sides
        // of the partition. This test was self-consistent either way, which is
        // exactly why it had to move deliberately: narrowing to the surface half
        // would have kept it green while quietly dropping `routing/peer/mode`
        // out of a partition whose whole claim is EXHAUSTIVENESS over what the
        // reader applies.
        let honoured_by_the_reader = || {
            HONOURED_CONFIG_KEYS
                .iter()
                .chain(WZ_EXTENSION_HONOURED_KEYS)
                .copied()
        };
        let argv_only: Vec<&str> = honoured_by_the_reader()
            .filter(|k| !wire.contains(k) && !no_sink.contains(k))
            .collect();

        // EXHAUSTIVE: the three classes are the surface, with nothing left over
        // and nothing invented.
        let mut union: Vec<&str> = wire.clone();
        union.extend(no_sink.iter().copied());
        union.extend(argv_only.iter().copied());
        union.sort_unstable();
        let mut honoured: Vec<&str> = honoured_by_the_reader().collect();
        honoured.sort_unstable();
        assert_eq!(
            union, honoured,
            "the three classes are not a partition of the honoured surface"
        );

        // The tally, printed rather than asserted: it is the size of open debt
        // 220 in this build, and a round that moves a key from `argv only` to
        // `wire` should be able to read the number without re-deriving it. An
        // assertion on it would be a count guard over a BUILD-DEPENDENT set,
        // which is the shape this project has paid for twice.
        eprintln!(
            "config-effect classes: wire {} / no sink {} / argv only {} of {} honoured",
            wire.len(),
            no_sink.len(),
            argv_only.len(),
            HONOURED_CONFIG_KEYS.len()
        );
        eprintln!("config-effect argv-only: {argv_only:?}");

        // ANTI-VACUITY, both ends. An empty `wire` would mean 220 gained nothing
        // and this test would still pass; an empty `argv only` would mean the
        // debt is closed, which is a claim that has to be made deliberately and
        // not arrived at by a list going quiet.
        assert!(
            !wire.is_empty(),
            "no key is proven on the wire, so this partition measures nothing"
        );
        assert!(
            !argv_only.is_empty(),
            "no key is argv-only any more — open debt 220 is closed, and closing \
             it is a decision to record rather than a state to discover here"
        );
    }

    /// Every `argv only` key says WHY it is still one, in a kind that names its
    /// own evidence.
    ///
    /// R2165b (open-debt item 220) — the test above partitions the honoured
    /// surface into `wire` / `no sink` / `argv only` and counts the third. That
    /// count is a single number over a blob, and the item's own last sentence
    /// said the blob holds three different situations that "are not yet
    /// separated". Undivided, it cannot answer the only question a next round
    /// asks: which key is one wiring away from `wire`, and which will never get
    /// there? This test is that division, and it is a GATE rather than a note
    /// because a kind kept in prose is the class this project has paid for
    /// repeatedly — prose does not fail when the tree moves under it.
    #[test]
    fn every_argv_only_key_says_which_kind_of_unproven_it_is() {
        let no_sink = config_keys_the_demo_drops();
        let wire: Vec<&str> = CONFIG_KEYS_PROVEN_ON_THE_WIRE.to_vec();
        // R2230 (open-debt items 579 / 582) — the union of BOTH honoured lists,
        // for the reason the two sites above use it: this ledger classes keys the
        // READER applies, and a honoured extension is applied like any other.
        // Narrowing to the surface half would drop a key from the ledger's
        // population without any decision being taken about it.
        let mut argv_only: Vec<&str> = HONOURED_CONFIG_KEYS
            .iter()
            .chain(WZ_EXTENSION_HONOURED_KEYS)
            .copied()
            .filter(|k| !wire.contains(k) && !no_sink.contains(k))
            .collect();
        argv_only.sort_unstable();

        let mut ledgered: Vec<&str> = ARGV_ONLY_KIND_LEDGER.iter().map(|(k, ..)| *k).collect();
        ledgered.sort_unstable();

        // THE LEDGER'S POPULATION IS `honoured MINUS wire`, NOT `argv only`,
        // and the difference is the whole correctness of this gate.
        //
        // `argv only` is BUILD-DEPENDENT: `config_keys_the_demo_drops` answers
        // per `cfg!(feature = ..)`, so a key with no sink in a narrow build has
        // one in a wide build and crosses into `argv only` there. MEASURED, and
        // it is why this assertion is shaped the way it is: at `--features
        // zenoh-config` the class is 20 keys, and at the 44-feature build the
        // pre-push hook runs it is 30 -- the ten that differ are exactly the
        // ones the narrow build drops. A ledger held EQUAL to `argv only` is
        // therefore a gate that can only pass under one build, which is not a
        // property this file gets to have.
        //
        // Both source lists here are plain consts, so `honoured - wire` is the
        // same set under every build, and holding the ledger to it keeps both
        // directions that matter:
        //
        //  * nothing LEAKS -- a new honoured key without a row fails, in every
        //    build rather than only the wide one;
        //  * a row RETIRES when its key moves to `wire`, which is the whole
        //    point of item 220, so the gate fires on the debt being PAID and
        //    not merely on regression.
        // R2230 (open-debt items 579 / 582) — BOTH honoured lists, matching the
        // `argv_only` above. The ledger's job is "every key the reader applies
        // and the wire has not yet proven", and a honoured extension is applied
        // exactly like a surface key; a row already exists for
        // `routing/peer/mode` and narrowing here would have DEMANDED its
        // retirement, which is the opposite of what happened to it.
        let mut expected: Vec<&str> = HONOURED_CONFIG_KEYS
            .iter()
            .chain(WZ_EXTENSION_HONOURED_KEYS)
            .copied()
            .filter(|k| !wire.contains(k))
            .collect();
        expected.sort_unstable();
        assert_eq!(
            ledgered, expected,
            "the kind ledger must name every honoured key that is not yet \
             wire-proven — no more (retire a row when its key reaches `wire`) \
             and no fewer (a new key must arrive with its kind)"
        );

        // And the build-dependent class must be COVERED by it. This is implied
        // by the equality above, and asserted anyway because it is the property
        // a reader of this test actually wants: whatever this build calls
        // `argv only`, every one of those keys says which kind it is.
        for key in &argv_only {
            assert!(
                ledgered.contains(key),
                "{key} is argv-only in this build and has no kind row"
            );
        }

        // One row per key: a duplicate would let two kinds be claimed at once
        // and the partition above would still pass.
        let mut seen = ledgered.clone();
        seen.dedup();
        assert_eq!(seen.len(), ledgered.len(), "a key is ledgered twice");

        let kinds = [KIND_NOT_YET_READ, KIND_OFF_WIRE, KIND_LEG_JUDGED];
        for (key, kind, evidence) in ARGV_ONLY_KIND_LEDGER {
            assert!(
                kinds.contains(kind),
                "{key} claims kind {kind:?}, which is not one of the three"
            );
            // An evidence has to CITE. The three kinds cite different things --
            // an upstream file, a flag, a test function -- so the check is for
            // a citation's shape rather than for any one vocabulary: a bare
            // "it is obvious" cannot satisfy it, which is the failure this
            // gate exists to make impossible.
            assert!(
                evidence.len() >= 60,
                "{key}: evidence is too short to be one: {evidence:?}"
            );
            let cites = evidence.contains(".rs:")
                || evidence.contains("--")
                || evidence.contains("apfull_");
            assert!(
                cites,
                "{key}: evidence names nothing checkable (want an upstream \
                 file:line, the flag it expands to, or a test function): \
                 {evidence:?}"
            );
        }

        // ANTI-VACUITY, per kind and in both directions -- the same discipline
        // the partition test applies to `wire` and `argv only`, applied to the
        // split. An empty kind is never silently fine:
        //
        // * `not-yet-read` empty means either the queue is exhausted (a
        //   DECISION to record) or, far likelier, rows were mis-sorted into
        //   `off-wire` and 220 now looks smaller than it is;
        // * `off-wire` empty means every remaining key is reachable by a
        //   fixture, which would be news;
        // * `leg-judged` empty means the adminspace legs stopped being
        //   counted, i.e. this ledger drifted from the tests it cites.
        //
        // R2204 (open-debt item 220) — THE DECISION THE FIRST BULLET ASKED FOR
        // IS RECORDED HERE: the queue IS exhausted. `not-yet-read` is empty, and
        // it is the ONE kind that may be, because emptying it is what item 220
        // exists to do.
        //
        // ⛔ That is a permission for one kind, not an exemption, and the reason
        // it cannot be abused is STRUCTURAL rather than written down. This
        // ledger's population is pinned to `honoured MINUS wire` by the
        // assertion above, so a row leaves it by ONE route: its key entering
        // `CONFIG_KEYS_PROVEN_ON_THE_WIRE`. There is nowhere else for a
        // `not-yet-read` row to go, and the fear in the first bullet — a
        // mis-sort into `off-wire` — does not empty this kind, it MOVES the row,
        // which leaves the total unchanged and the row's evidence still held to
        // naming a flag and a search. So an empty queue here means exactly nine
        // keys reached the wire, and the wire list is what says which.
        //
        // The other two kinds keep the old rule unchanged: neither has a route
        // out, so an empty one is a list gone quiet.
        for kind in kinds {
            let n = ARGV_ONLY_KIND_LEDGER
                .iter()
                .filter(|(_, k, _)| *k == kind)
                .count();
            if kind == KIND_NOT_YET_READ {
                if n == 0 {
                    eprintln!(
                        "argv-only kind {kind:?} is EXHAUSTED — every key a frame \
                         carries has been read off one; open-debt item 220's \
                         queue is empty"
                    );
                }
                continue;
            }
            assert!(
                n > 0,
                "kind {kind:?} is empty — that is a decision to record, not a \
                 state to arrive at by a list going quiet"
            );
        }

        // The per-kind tally, PRINTED not asserted, for the same reason the
        // partition above prints its own: it is build-dependent, and a count
        // guard over a build-dependent set is a shape this project has paid
        // for twice. A round moving a key should read these numbers rather
        // than re-derive them.
        for kind in kinds {
            let members: Vec<&str> = ARGV_ONLY_KIND_LEDGER
                .iter()
                .filter(|(_, k, _)| *k == kind)
                .map(|(key, ..)| *key)
                .collect();
            eprintln!("argv-only kind {} ({}): {members:?}", kind, members.len());
        }
    }

    /// READ and APPLIED are different sets, and a key that is read while
    /// reaching nothing lands in both halves correctly.
    ///
    /// R2081 (open-debt item 208) — the old report printed one list and called it
    /// "honoured", so an operator asking "did my setting take effect" had to diff
    /// it against the `argv +=` line themselves. A key the reader honours while
    /// this build has no sink for it is the sharp case: it belongs in READ and
    /// must NOT appear in APPLIED.
    ///
    /// R2112 (open-debt items 102 + 210) — this test USED to name
    /// `timestamping/enabled` here, and that key moved: it now reaches
    /// `--timestamping` and therefore lands in APPLIED. Rewriting the fixture
    /// rather than deleting the test is the point — the split it measures is
    /// still real, only the key that has no sink has changed, and the one that
    /// moved is now this test's CONTROL below.
    ///
    /// R2145 (open-debt item 209) — and it happened a SECOND time, to
    /// `scouting/multicast/enabled`, the key the doc above calls the sharp case.
    /// Twice is a pattern: a hardcoded example of "the key with no sink" rots
    /// every time this demo learns one, and the rot arrives looking like a
    /// failure of this test rather than like progress. So the subject is now
    /// DERIVED from the build-dependent set the binary already computes, with
    /// its own fixture document, and an empty set is a failure rather than a
    /// quiet pass.
    #[test]
    fn a_key_that_is_read_while_reaching_nothing_is_not_reported_as_applied() {
        let dropped = config_keys_the_demo_drops();
        let key = *dropped.first().unwrap_or_else(|| {
            panic!(
                "no key in this build reaches nothing, so this test has no \
                 subject and would pass by measuring nothing. If that is \
                 genuinely true it is news, and this is where to read it."
            )
        });
        let variant = honoured_key_fixtures()
            .into_iter()
            .find(|(k, _, _)| *k == key)
            .map(|(_, _, variant)| variant)
            .unwrap_or_else(|| panic!("{key}: no fixture row names it"));
        let exp = expand(cli_for(key), variant).expect("the fixture is readable");

        assert!(exp.named.contains(&key), "{key}: {:?}", exp.named);
        assert!(
            exp.read_but_not_applied().contains(&key),
            "{key}: {:?}",
            exp.read_but_not_applied()
        );
        assert!(
            !exp.applied().contains(&key),
            "{key}: a key with no sink in this build was reported as applied: \
             {:?}",
            exp.applied()
        );

        // The CONTROL, and it is what makes the split a measurement rather than
        // a relabelling: a key that DOES reach a flag here must land in APPLIED.
        let reaching = expand(
            &["--config", "z.json5", "--listen", "tcp/127.0.0.1:1"],
            r#"{ mode: "peer", transport: { unicast: { max_links: 3 } } }"#,
        )
        .expect("the fixture is readable");
        assert!(
            reaching.applied().contains(&"transport/unicast/max_links"),
            "{:?}",
            reaching.applied()
        );
        assert!(reaching.read_but_not_applied().is_empty());

        // The two halves partition `named` — neither drops a key nor invents one.
        for e in [&exp, &reaching] {
            let mut both = e.applied();
            both.extend(e.read_but_not_applied());
            both.sort_unstable();
            let mut named = e.named.clone();
            named.sort_unstable();
            assert_eq!(both, named, "the report's two halves are not a partition");
        }
    }

    /// R2112 (open-debt item 210) — `timestamping/enabled` reaches an argv flag,
    /// and the flag it reaches carries the value the DOCUMENT resolved for this
    /// node's role.
    ///
    /// Three arms, because the key is MODE-DEPENDENT and a single arm cannot
    /// tell "the expansion honours the key" from "the expansion emits a
    /// constant":
    ///
    /// 1. A PEER asking to stamp. Upstream's shipped map disables a peer
    ///    (`{ router: true, peer: false, client: false }`,
    ///    `DEFAULT_CONFIG.json5:206`), so `true` is a difference the file asked
    ///    for and the flag carries it.
    /// 2. A ROUTER asking NOT to stamp. Same key, opposite value, and the flag
    ///    carries THAT — this is the arm that fails if the expansion hard-codes
    ///    a side.
    /// 3. A ROUTER stating the shipped default. No flag: an added argument must
    ///    be a DIFFERENCE, which is this expansion's rule for every other key
    ///    (see the `routing/peer/mode` arm), and a redundant `--timestamping
    ///    true` would report as Expanded while changing nothing.
    ///
    /// R2203 (open-debt item 220) — and all three arms are now BUILD-SPLIT,
    /// because R2112's claim was only ever half true. `--timestamping` is
    /// parsed in every build and reaches `NodeHlc::for_node_by`, which without
    /// `time-hlc` is a zero-sized type whose `is_stamping()` is false: the flag
    /// arrives and NOTHING stamps. Measured by the wire sweep, which read `bare`
    /// for both documents on a lane that had every other feature this key needs.
    /// So the key now sits in `config_keys_the_demo_drops` behind that cfg, and
    /// this test asserts the OTHER side of the split rather than being narrowed
    /// to the build that still passes it — a `#[cfg]`-ed-out arm would leave the
    /// narrow build's behaviour unasserted, which is how the half-truth survived.
    #[test]
    fn the_timestamping_key_reaches_the_flag_that_carries_it() {
        // The build split, stated once and read three times below.
        let has_sink = cfg!(feature = "time-hlc");

        let stamping_peer = expand(
            &["--config", "z.json5"],
            r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 timestamping: { enabled: true } }"#,
        )
        .expect("the fixture is readable");
        assert_eq!(
            stamping_peer.applied().contains(&"timestamping/enabled"),
            has_sink,
            "a peer that asked to stamp must report the key APPLIED where this \
             build can stamp, and READ-but-not-applied where it cannot: {:?}",
            stamping_peer.applied()
        );
        assert_eq!(
            argv_pair(&stamping_peer.added, "--timestamping"),
            has_sink.then_some("true"),
            "the flag must carry the document's value, and must be withheld \
             entirely by a build with no clock to stamp with: {:?}",
            stamping_peer.added
        );

        let quiet_router = expand(
            &["--config", "z.json5"],
            r#"{ mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 timestamping: { enabled: false } }"#,
        )
        .expect("the fixture is readable");
        assert_eq!(
            quiet_router.applied().contains(&"timestamping/enabled"),
            has_sink,
            "a router that asked NOT to stamp must report the key APPLIED where \
             this build can stamp: {:?}",
            quiet_router.applied()
        );
        assert_eq!(
            argv_pair(&quiet_router.added, "--timestamping"),
            has_sink.then_some("false"),
            "the flag must carry the document's value, not a constant: {:?}",
            quiet_router.added
        );

        let default_router = expand(
            &["--config", "z.json5"],
            r#"{ mode: "router", listen: { endpoints: ["tcp/127.0.0.1:0"] },
                 timestamping: { enabled: true } }"#,
        )
        .expect("the fixture is readable");
        assert!(
            argv_pair(&default_router.added, "--timestamping").is_none(),
            "a file stating zenoh's own default for this role must add no flag: {:?}",
            default_router.added
        );
        assert_eq!(
            default_router.applied().contains(&"timestamping/enabled"),
            has_sink,
            "no flag is needed, but a build that CAN stamp does what the file \
             says, so the key is applied there — and a build that cannot has \
             reached nothing, whichever way the document leans: {:?}",
            default_router.applied()
        );
        // ANTI-VACUITY for the split itself. Whichever build this is, the key
        // must be in the report SOMEWHERE — `applied` on one side of the cfg and
        // `read_but_not_applied` on the other. A key that fell out of both
        // halves would satisfy every `assert_eq!` above by absence.
        for exp in [&stamping_peer, &quiet_router, &default_router] {
            let mut both = exp.applied();
            both.extend(exp.read_but_not_applied());
            assert!(
                both.contains(&"timestamping/enabled"),
                "the key left the report entirely, so the assertions above are \
                 about nothing: {both:?}"
            );
        }
    }

    /// The value an emitted `<flag> <value>` pair carries, or `None` when the
    /// flag was not emitted at all.
    fn argv_pair<'a>(added: &'a [String], flag: &str) -> Option<&'a str> {
        added
            .iter()
            .position(|a| a == flag)
            .and_then(|i| added.get(i + 1))
            .map(String::as_str)
    }

    /// The expansion carries the other-modes axis and the node's own role out to
    /// the report, rather than losing them at the boundary.
    #[test]
    fn the_expansion_carries_what_the_other_modes_line_needs() {
        let exp = expand(
            &["--config", "z.json5", "--listen", "tcp/127.0.0.1:1"],
            r#"{ mode: "client", timestamping: { enabled: { router: true } } }"#,
        )
        .expect("the fixture is readable");
        assert_eq!(exp.stated_for_other_modes, vec!["timestamping/enabled"]);
        assert_eq!(exp.mode, WhatAmI::Client);
        assert!(!exp.named.contains(&"timestamping/enabled"));
    }

    // ── R2072 (open-debt item 496) — the deployment check ────────────────
    //
    // Every fixture below states a defect AND the legitimate shape one
    // character away from it, in the same test. R2070b built `validate_topology`
    // that way and this surface inherits the reason: a false positive here tells
    // an operator their working deployment is broken, which is worse than the
    // silence it replaces.

    /// [`check_topology_for_build`] over a fixed set of in-memory files, with
    /// the command line DERIVED from them so no fixture can name one file and
    /// hand over another.
    ///
    /// The census is named rather than taken from this binary (R2070): every
    /// fixture here asks whether these documents can form a network, and that
    /// answer must not move when cargo's feature selection does.
    fn check(files: &[(&str, &str)]) -> Result<String, String> {
        let owned: Vec<(String, String)> = files
            .iter()
            .map(|(path, source)| (String::from(*path), String::from(*source)))
            .collect();
        let mut cli: Vec<String> = Vec::new();
        for (path, _) in &owned {
            cli.push(String::from("--check-topology"));
            cli.push(path.clone());
        }
        check_topology_for_build(
            &cli,
            |wanted| {
                owned
                    .iter()
                    .find(|(path, _)| path == wanted)
                    .map(|(_, source)| source.clone())
                    .ok_or_else(|| String::from("the fixture named a file it does not carry"))
            },
            wz::runtime_tokio::zenoh_config::ZENOH_LINK_PROTOCOLS,
        )
        .expect("the flag was on the command line")
    }

    const RTR_9: &str =
        r#"{ id: "rtr", mode: "router", listen: { endpoints: ["tcp/10.0.0.9:7447"] } }"#;
    const CLIENT_TO_9: &str =
        r#"{ id: "c1", mode: "client", connect: { endpoints: ["tcp/10.0.0.9:7447"] } }"#;

    /// A command line without the flag opens no file and judges nothing.
    ///
    /// The control for every fixture below: without it a reader that answered
    /// unconditionally would pass all of them and also fire on every ordinary
    /// run of this binary.
    #[test]
    fn without_the_flag_the_check_reads_nothing_and_judges_nothing() {
        let out = check_topology(&argv(&["--listen", "127.0.0.1:1"]), |_| {
            panic!("a command line without the flag must not open a file")
        });
        assert!(out.is_none(), "{out:?}");
    }

    /// A dial no node here answers is named; the SAME dialer beside the node
    /// that does answer it is not.
    ///
    /// The two sets differ by one digit of one address. A check that reported
    /// both would be telling an operator their working deployment is broken.
    #[test]
    fn a_dial_no_node_here_answers_is_named_and_the_matching_pair_is_not() {
        const DIALER: &str =
            r#"{ id: "edge", mode: "peer", connect: { endpoints: ["tcp/10.0.0.9:7447"] } }"#;
        const ELSEWHERE: &str =
            r#"{ id: "rtr", mode: "router", listen: { endpoints: ["tcp/10.0.0.8:7447"] } }"#;

        let err = check(&[("edge.json5", DIALER), ("rtr.json5", ELSEWHERE)])
            .expect_err("nothing in this set listens on 10.0.0.9");
        assert!(
            err.contains(r#"edge connects to "tcp/10.0.0.9:7447""#),
            "{err}"
        );

        let ok = check(&[("edge.json5", DIALER), ("rtr.json5", RTR_9)])
            .expect("the dial is answered by the node beside it");
        assert!(ok.contains("2 node(s) can form"), "{ok}");
    }

    /// One concrete address claimed twice is named; two nodes on the same
    /// WILDCARD are not.
    ///
    /// The control is the harder half. `tcp/0.0.0.0:7447` on two nodes is two
    /// machines doing the ordinary thing, and calling that a collision would
    /// refuse the commonest deployment there is.
    #[test]
    fn one_address_claimed_twice_is_named_and_two_wildcard_binds_are_not() {
        const B_9: &str =
            r#"{ id: "b", mode: "router", listen: { endpoints: ["tcp/10.0.0.9:7447"] } }"#;
        const WILD_A: &str =
            r#"{ id: "a", mode: "router", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#;
        const WILD_B: &str =
            r#"{ id: "b", mode: "router", listen: { endpoints: ["tcp/0.0.0.0:7447"] } }"#;

        let err = check(&[("a.json5", RTR_9), ("b.json5", B_9)])
            .expect_err("two nodes cannot both bind one address");
        assert!(err.contains("is claimed by rtr, b"), "{err}");

        let ok = check(&[("a.json5", WILD_A), ("b.json5", WILD_B)])
            .expect("two machines binding every interface is not a collision");
        assert!(ok.contains("2 node(s) can form"), "{ok}");
    }

    /// A set of nothing but clients is named, and adding the one node that
    /// listens clears it.
    ///
    /// The two sets differ by exactly one node, so a check that passed both
    /// would be answering something other than the question asked.
    #[test]
    fn a_set_of_only_clients_is_named_and_one_listening_node_clears_it() {
        const C2: &str =
            r#"{ id: "c2", mode: "client", connect: { endpoints: ["tcp/10.0.0.9:7447"] } }"#;

        let err = check(&[("c1.json5", CLIENT_TO_9), ("c2.json5", C2)])
            .expect_err("no node of the set listens");
        assert!(err.contains("every node is a client"), "{err}");

        let ok = check(&[
            ("c1.json5", CLIENT_TO_9),
            ("c2.json5", C2),
            ("rtr.json5", RTR_9),
        ])
        .expect("the router is what they attach to");
        assert!(ok.contains("3 node(s) can form"), "{ok}");
    }

    /// A defect belonging to ONE node is named with the file that carried it,
    /// and the bad file is SECOND on purpose — a report that always printed the
    /// first path would pass a test that only asked whether a path appeared.
    #[test]
    fn a_per_node_defect_is_named_with_the_file_that_carried_it() {
        const BAD: &str =
            r#"{ id: "edge", mode: "peer", connect: { endpoints: ["banana/10.0.0.9:7447"] } }"#;

        let err = check(&[("rtr.json5", RTR_9), ("edge.json5", BAD)])
            .expect_err("`banana` is not a link protocol zenoh carries");
        assert!(err.contains("edge.json5:"), "{err}");
        assert!(!err.contains("rtr.json5:"), "{err}");
    }

    /// A clean verdict still names every key the check could not read.
    ///
    /// Without those lines "these can form a network" is read as "these files
    /// are understood", and an operator would be told nothing about the part of
    /// their file that wz passed over.
    ///
    /// ⚠ R2652 — THE KEY MOVED AND ITS STALENESS IS LOUD NOW. This test used to
    /// state `access_control/enabled` and read as an argument as much as a
    /// fixture: "an operator whose access-control block decides who may connect
    /// at all would have been told nothing about it". R2652 honoured all five
    /// `access_control` keys, so the check READS that block and the assertion
    /// went red.
    ///
    /// ⛔ THE REPAIR IS NOT A DERIVATION FROM THE REGISTRY, and the first cut
    /// WAS one — it read `UNHONOURED_UPSTREAM_CONFIG_KEYS` here and picked the
    /// first member. That is worse, measured: `unhonoured_kind_evidence_gate.py`
    /// excludes any file whose CODE names an `UNHONOURED_*` constant, because
    /// such a file gets its keys from the list rather than citing them — so the
    /// derivation turned this whole file into an "enumerator" and DELETED the
    /// `asserted-ignored` citation it carries for `transport/link/tx/threads`,
    /// the only row of that kind in the ledger. Naming a different unhonoured
    /// key here is no better: this file is swept for citations, so a new key
    /// literal would demand a ledger row of its own.
    ///
    /// So the fixture reuses the key this file ALREADY cites, and the assertion
    /// below is what makes the choice self-reporting: the day that key becomes
    /// honoured, this fails by name and says to pick another.
    #[test]
    fn a_clean_verdict_still_names_every_key_the_check_could_not_read() {
        const IGNORED_KEY: &str = "transport/link/tx/threads";
        assert!(
            !wz::runtime_tokio::zenoh_config::honours_config_key(IGNORED_KEY),
            "{IGNORED_KEY} is honoured now, so it cannot stand for a key the \
             check could not read — pick another key this file already cites"
        );
        const WITH_IGNORED: &str = r#"{ id: "rtr", mode: "router",
             listen: { endpoints: ["tcp/10.0.0.9:7447"] },
             transport: { link: { tx: { threads: 8 } } } }"#;

        let ok = check(&[("rtr.json5", WITH_IGNORED)]).expect("one router is a network of one");
        assert!(
            ok.contains(&format!("rtr.json5: IGNORED {IGNORED_KEY}")),
            "{ok}"
        );
        assert!(ok.contains("1 node(s) can form"), "{ok}");
    }

    /// A verdict reached over a mode-less document says which reading it was
    /// reached under.
    ///
    /// R2109 (open-debt item 514) — the same seam as the `--config` report one
    /// surface over, and sharper: this check's ENTIRE answer is a function of
    /// the roles. The fixture is a lone node whose file names `listen` and
    /// nothing else; the check grades it as the router `--config` starts from
    /// it, a zenoh library session would open it as a peer, and "1 node(s) can
    /// form the network they describe" is true of both while meaning different
    /// networks.
    #[test]
    fn a_verdict_over_a_mode_less_document_says_which_reading_it_used() {
        use wz::runtime_tokio::zenoh_config::{DAEMON_DEFAULT_MODE, LIBRARY_DEFAULT_MODE};

        const SILENT: &str = r#"{ id: "edge", listen: { endpoints: ["tcp/10.0.0.9:7447"] } }"#;
        let ok = check(&[("edge.json5", SILENT)]).expect("one node is a network of one");
        assert!(ok.contains("edge.json5: MODE UNSTATED"), "{ok}");
        for role in [LIBRARY_DEFAULT_MODE.to_str(), DAEMON_DEFAULT_MODE.to_str()] {
            assert!(ok.contains(role), "the note never names `{role}`: {ok}");
        }
        assert!(
            ok.contains(&format!(
                "read as `{}` (as a zenoh daemon reads it)",
                DAEMON_DEFAULT_MODE.to_str()
            )),
            "the check reads the file as --config does: {ok}"
        );

        // CONTROL: the SAME node with the key written carries no such line, so
        // the assertion above is about the silence and not about the check
        // having grown a line it always prints.
        let ok = check(&[("rtr.json5", RTR_9)]).expect("one router is a network of one");
        assert!(!ok.contains("MODE UNSTATED"), "{ok}");
    }

    /// A file that cannot be read, or that reads but is not a config, ABORTS
    /// the check rather than being dropped from the set.
    ///
    /// The discriminator is what the remaining nodes would say without it. The
    /// absent file here is the ROUTER, so a check that skipped it would report
    /// "every node is a client" plus a dangling dial — findings about a
    /// deployment that is fine, manufactured by a typo in a path.
    #[test]
    fn a_file_that_cannot_be_read_aborts_rather_than_shrinking_the_set() {
        let err = check_topology_for_build(
            &argv(&[
                "--check-topology",
                "c1.json5",
                "--check-topology",
                "rtr.json5",
            ]),
            |wanted| match wanted {
                "c1.json5" => Ok(String::from(CLIENT_TO_9)),
                other => Err(format!("cannot read {other}: no such file")),
            },
            wz::runtime_tokio::zenoh_config::ZENOH_LINK_PROTOCOLS,
        )
        .expect("the flag was on the command line")
        .expect_err("a file that cannot be read is not a deployment");
        assert!(err.contains("cannot read rtr.json5"), "{err}");
        assert!(!err.contains("every node is a client"), "{err}");

        let err = check(&[("c1.json5", CLIENT_TO_9), ("rtr.json5", "{ mode: ")])
            .expect_err("a truncated document is not a node");
        assert!(err.contains("rtr.json5:"), "{err}");
        assert!(!err.contains("every node is a client"), "{err}");
    }
}

/// R311y791 — every occurrence of a repeatable `--flag <value>` pair, in argv
/// order. [`parse_pair`] returns the FIRST and silently discards the rest,
/// which is the right shape for a flag that names one thing (one endpoint, one
/// token) and the wrong one for a flag that names a SET.
///
/// Argv order is preserved and load-bearing for the caller that needed this:
/// `--liveliness-subscribe` declares one subscriber per occurrence on ONE
/// session, and "the second subscriber" is only a meaningful phrase if the
/// order the operator wrote is the order the demo declares in.
pub(crate) fn parse_pairs(args: &[String], flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == flag {
            if let Some(v) = it.next() {
                out.push(v.clone());
            }
        }
    }
    out
}

/// R311y786 — parse `--connect-retry <init_ms>,<max_ms>,<factor>` into the
/// outbound re-dial schedule (zenoh's `connect.retry`:
/// `period_init_ms` / `period_max_ms` / `period_increase_factor`). Absent =>
/// `Ok(None)` and the caller keeps [`RetryPolicy::ZENOH_DEFAULT`], which is what
/// stock zenoh resolves for a config that omits the section.
///
/// Returns `Result` rather than calling `std::process::exit`, for one reason: a
/// parser that exits cannot be tested,
/// and the accept/reject SET is the whole content of this function. The caller
/// turns `Err` into the same exit code — a malformed value is REFUSED, never
/// degraded to the default. A silently-defaulted schedule is the failure mode
/// that looks healthy: the node runs, dials, reconnects, and paces itself by a
/// cadence the operator did not ask for and no log line contradicts.
///
/// A factor BELOW 1.0 is rejected, though the schedule itself would merely
/// collapse to zero (see [`RetryPeriod::next_ms`](wz::runtime_tokio::retry_period::RetryPeriod::next_ms)):
/// a shrinking retry period is not a configuration anyone means, and at this
/// layer — the one taking human input — the honest answer is a refusal rather
/// than a busy-loop the operator has to diagnose from behaviour.
/// R311y849 WIDENS the gate to the UNION of this parser's consumers, which is
/// now `--router-hat` AND `--peer`. It read `router-hat-router` alone on the
/// premise that `--router-hat` is "the run-mode that owns a connect list" — and
/// that premise was never true: `--peer <addr>` binds AND dials every
/// `--connect`, takes a comma-separated list, and re-dials a refused target on
/// this very schedule. Measured before the fix: a peer given
/// `--connect-retry 300,300,1` retried at 1s then 2s (zenoh's default), and a
/// peer given `--connect-retry banana` did not refuse — the arm never reached
/// the parser, so neither the value nor its VALIDATION applied.
///
/// R2158 (open-debt item 230) RETIRES the `cfg` this doc block used to carry,
/// by the SAME R311y845 rule that put it there: cfg on the set of consumers.
/// That set gained a THIRD member — the client `--reconnect` supervisor
/// ([`crate::runner::client_reconnect_policy`]) — and `crate::runner::reconnect`
/// is ungated, so the union of the consumers is now unconditional and a `cfg`
/// spelling it would be a rule with no subject. What the schedule MEANS when the
/// operator says nothing still differs per consumer, and that answer lives at
/// each consumer rather than here: this function reports what was asked for, or
/// nothing.
///
/// Consequence for CI, restated for the same reason: the tests below are no
/// longer feature-selected either, so every lane that runs this module runs
/// them. The C1ay step that names a feature does so for the OTHER cases in the
/// module, not for these.
pub(crate) fn parse_connect_retry(args: &[String]) -> Result<Option<RetryPolicy>, String> {
    parse_retry_schedule(args, "--connect-retry")
}

/// R2633 — `--router-link-weight <zid>=<weight>`, repeatable: the weights this
/// ROUTER advertises on its links to named neighbours (zenoh
/// `routing.router.linkstate.transport_weights`).
///
/// REPEATABLE rather than one comma-separated value, because the key names a SET
/// and [`parse_pairs`]' own doc draws that line; and `Result` rather than an
/// exit, for [`parse_connect_retry`]'s reason — the accept/reject set is the
/// whole content of this function and a parser that exits cannot be tested.
///
/// Every refusal here is one a stock zenohd makes on the equivalent document,
/// measured against the pinned binary (R2633): an uppercase or leading-zero zid
/// ("Invalid id"), a zero or over-wide weight ("expected a nonzero u16"). The
/// DUPLICATE destination is deliberately NOT refused here — it is refused by
/// [`link_weights_from_config`](wz::runtime_tokio::routing_policy::link_weights_from_config),
/// where upstream refuses it, so the flag and the config file are judged by one
/// rule instead of two.
///
/// ⛔ Gated on `router-hat-router`, and the gate is the TYPES' as much as the
/// sink's: `wz-routing-graph` is an OPTIONAL dependency of the runtime crate,
/// pulled in by `routing-peer`, so `TransportWeight` does not exist in a build
/// without it. R2633's first cut left this ungated and reached `Zid` through a
/// feature-gated module — measured by the count-guard gate, which reported five
/// demo legs producing NO libtest summary, because a build that cannot compile
/// runs no tests. A build without the router hat DROPS the key (see
/// [`config_keys_the_demo_drops`]) rather than expanding into a flag it has no
/// parser for.
#[cfg(feature = "router-hat-router")]
pub(crate) fn parse_router_link_weights(
    args: &[String],
) -> Result<Vec<wz::runtime_tokio::routing_policy::TransportWeight>, String> {
    use core::num::NonZeroU16;
    let mut out = Vec::new();
    for raw in parse_pairs(args, "--router-link-weight") {
        let (zid_text, weight_text) = raw
            .split_once('=')
            .ok_or_else(|| format!("--router-link-weight expects <zid>=<weight>, got {raw:?}"))?;
        let bytes = wz::runtime_tokio::zid_hex::zenoh_hex_to_zid(zid_text).ok_or_else(|| {
            format!(
                "--router-link-weight {raw:?}: {zid_text:?} is not a zid \
                 (lowercase hex, no leading zero, at most 16 bytes)"
            )
        })?;
        let weight = weight_text
            .parse::<u16>()
            .ok()
            .and_then(NonZeroU16::new)
            .ok_or_else(|| {
                format!("--router-link-weight {raw:?}: {weight_text:?} is not 1..=65535")
            })?;
        out.push(wz::runtime_tokio::routing_policy::TransportWeight {
            dst_zid: wz::runtime_tokio::routing_policy::Zid::from_slice(&bytes),
            weight,
        });
    }
    Ok(out)
}

/// R2159 (open-debt item 229) — `--listen-retry <init_ms>,<max_ms>,<factor>`,
/// the BIND phase's schedule (zenoh's `listen.retry`).
///
/// A second flag rather than a widening of `--connect-retry`, because upstream
/// keeps two blocks and a deploy routinely wants one of them: a node whose
/// router boots slowly widens its DIAL pacing, a node racing a departing
/// process for a port widens its BIND pacing, and neither implies the other.
pub(crate) fn parse_listen_retry(args: &[String]) -> Result<Option<RetryPolicy>, String> {
    parse_retry_schedule(args, "--listen-retry")
}

/// The acceptance POLICY for a retry schedule, in ONE place for both flags.
///
/// R2159 extracted it rather than copying the body: a factor below 1.0 is
/// refused here and nowhere else (see [`parse_connect_retry`]'s doc), and the
/// config expansion routes a file's block through the flag precisely so that a
/// document reaches the same boundary a command line does. Two copies would be
/// two boundaries, which is the one thing this arrangement exists to prevent.
fn parse_retry_schedule(args: &[String], flag: &str) -> Result<Option<RetryPolicy>, String> {
    let Some(spec) = parse_pair(args, flag) else {
        return Ok(None);
    };
    let parts: Vec<&str> = spec.split(',').map(str::trim).collect();
    let [init, max, factor] = parts.as_slice() else {
        return Err(format!(
            "{flag}: `{spec}` is not a schedule; expected \
             <init_ms>,<max_ms>,<factor> (e.g. 1000,4000,2)"
        ));
    };
    let period_init_ms: u64 = init
        .parse()
        .map_err(|e| format!("{flag}: init `{init}` is not a millisecond count ({e})"))?;
    let period_max_ms: u64 = max
        .parse()
        .map_err(|e| format!("{flag}: max `{max}` is not a millisecond count ({e})"))?;
    let period_increase_factor: f64 = factor
        .parse()
        .map_err(|e| format!("{flag}: factor `{factor}` is not a number ({e})"))?;
    if !period_increase_factor.is_finite() || period_increase_factor < 1.0 {
        return Err(format!(
            "{flag}: factor `{factor}` must be finite and >= 1.0 (1 = a \
             constant delay, 2 = zenoh's default doubling)"
        ));
    }
    // The ceiling is BELOW the opening wait: the very first retry would already
    // exceed a bound the operator declared. zenoh's `> 0` guard would simply
    // clamp on the second attempt and never report it, so the value is caught
    // here — where there is still someone to tell.
    if period_max_ms > 0 && period_max_ms < period_init_ms {
        return Err(format!(
            "{flag}: max {period_max_ms}ms is below init {period_init_ms}ms; \
             use 0 for no ceiling"
        ));
    }
    Ok(Some(RetryPolicy {
        period_init_ms,
        period_max_ms,
        period_increase_factor,
    }))
}

/// R2950 — `--scouting-delay <ms>` / `--connect-scouted <true|false>`, the argv
/// shape `scouting/delay` and `open/return_conditions/connect_scouted` expand
/// into, RESOLVED to a peer's start window: `None` when `connect_scouted` is
/// false, otherwise the delay, upstream's 500 ms when unstated. A malformed
/// value is an error, on [`parse_connect_retry`]'s rule.
pub(crate) fn parse_start_window(args: &[String]) -> Result<Option<std::time::Duration>, String> {
    let delay_ms = match parse_pair(args, "--scouting-delay") {
        None => SCOUTING_DELAY_DEFAULT_MS,
        Some(spec) => spec
            .trim()
            .parse::<u64>()
            .map_err(|e| format!("--scouting-delay: `{spec}` is not a millisecond count ({e})"))?,
    };
    let scouted = match parse_pair(args, "--connect-scouted").as_deref() {
        None | Some("true") => true,
        Some("false") => false,
        Some(other) => {
            return Err(format!(
                "--connect-scouted: `{other}` is neither `true` nor `false`"
            ))
        }
    };
    Ok(scouted.then(|| std::time::Duration::from_millis(delay_ms)))
}

/// Upstream's `scouting/delay` default
/// (`commons/zenoh-config/src/defaults.rs` @ `pub const delay: u64 = 500;`).
pub(crate) const SCOUTING_DELAY_DEFAULT_MS: u64 = 500;

/// R2159 (open-debt item 229) — `--connect-timeout <ms>` / `--listen-timeout
/// <ms>`, the argv shape `{connect,listen}/timeout_ms` expands into.
///
/// SIGNED, and that is the whole reason this is not `parse_pair` + `u64::parse`
/// at each site: `-1` is upstream's "never give up" and the router and peer
/// default for `connect`, so a parser that refused a negative would make the
/// default itself unspellable on the command line. `0` is upstream's "do not
/// retry" — a third meaning, not a zero-length budget — and
/// [`PhaseBudget::from_ms`](wz::runtime_tokio::startup_phase::PhaseBudget::from_ms)
/// is where all three are read, so the demo does not re-decide them.
///
/// A malformed value is an ERROR rather than a silent fallback, on
/// [`parse_connect_retry`]'s rule: a node that runs on a budget the operator
/// did not ask for, with no log line contradicting it, is the failure this key
/// exists to prevent.
pub(crate) fn parse_phase_timeout(
    args: &[String],
    flag: &str,
) -> Result<Option<wz::runtime_tokio::startup_phase::PhaseBudget>, String> {
    let Some(spec) = parse_pair(args, flag) else {
        return Ok(None);
    };
    let ms: i64 = spec.trim().parse().map_err(|e| {
        format!(
            "{flag}: `{spec}` is not a millisecond count ({e}); \
             -1 = never give up, 0 = one attempt, N = give up after N ms"
        )
    })?;
    Ok(Some(
        wz::runtime_tokio::startup_phase::PhaseBudget::from_ms(ms),
    ))
}

/// R2159 (open-debt item 229) — `--connect-exit-on-failure <true|false>` /
/// `--listen-exit-on-failure <true|false>`.
///
/// A VALUE and not a bare switch, for [`NodeTimestamping`]'s reason: the
/// defaults differ (`false` for a mesh dial, `true` for every bind), so a flag
/// that could only turn the behaviour ON would leave one of the two
/// non-defaults unspellable. `true` / `false` are the only spellings, because
/// they are the two the json5 key itself has.
pub(crate) fn parse_phase_exit_on_failure(
    args: &[String],
    flag: &str,
) -> Result<Option<bool>, String> {
    match parse_pair(args, flag) {
        None => Ok(None),
        Some(v) if v == "true" => Ok(Some(true)),
        Some(v) if v == "false" => Ok(Some(false)),
        Some(v) => Err(format!("{flag} expects true or false, got '{v}'")),
    }
}

/// R311y845 — WHERE `--scout` looks for its peers: zenoh's
/// `scouting/multicast/{address,interface,ttl}`, carried from argv to the
/// scouting socket.
///
/// Ungated on purpose, like every other flag in this file: the demo's rule is
/// that a flag's PARSE is identical in every build and only its EXECUTION is
/// feature-gated, so `--scout-addr` on a `scouting-active`-less binary reports
/// the same diagnostic as `--scout` itself rather than a parse error that
/// depends on the build.
///
/// `None` throughout means "no instruction", which is not the same as the
/// default: it is what lets the caller keep the compiled-in group without this
/// struct having to know what that group is.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ScoutSocketArgs {
    /// `--scout-addr <ip>:<port>` (or `[<ipv6>]:<port>`), as the one reader of
    /// `scouting/multicast/address` read it.
    pub(crate) address: Option<std::net::SocketAddr>,
    /// `--scout-iface <name-or-ip>`.
    pub(crate) interface: Option<String>,
    /// `--scout-ttl <n>`.
    pub(crate) ttl: Option<u32>,
}

impl ScoutSocketArgs {
    /// The group and port to join: what the operator named, or upstream's
    /// default when they named nothing.
    ///
    /// Extracted from the scouting path rather than left inline so the FALLBACK
    /// is testable. That half is the one with no other witness: a resolver that
    /// ignored `address` entirely would still bind a working socket and still
    /// discover peers on a default-configured network, so every test that does
    /// not pin the fallback passes in a world where the key does nothing.
    ///
    /// The asking and the answering directions both resolve here, so a network
    /// that moved neither has wz asking and answering on the one group upstream
    /// names (`UPSTREAM_SCOUT_MULTICAST_ADDRESS`).
    ///
    /// Gated on the UNION of its consumers — the `scouting-active` and
    /// `scouting-responder` binds and this file's own `zenoh-config` test — rather than
    /// silenced with `allow(dead_code)`. R311y845 shipped it ungated and the
    /// pre-push changed-crate run (DEFAULT features, where neither consumer
    /// compiles) refused it as dead code, which is the gate working: every
    /// local run in that round had carried `--features ...,scouting-active`, so
    /// nothing before the hook had built the arm where this is unreachable.
    #[cfg(any(
        feature = "scouting-active",
        feature = "scouting-responder",
        all(test, feature = "zenoh-config")
    ))]
    pub(crate) fn socket(&self) -> std::net::SocketAddr {
        self.address
            .unwrap_or(wz::runtime_tokio::config::UPSTREAM_SCOUT_MULTICAST_ADDRESS)
    }

    /// R2791 — this struct as the socket-facing config, so the scouting plane
    /// converts in ONE place instead of four hand-written literals.
    ///
    /// The four `runner.rs` callers each spelled the same three fields inline.
    /// That is the shape this round repaired one seam away: a hand conversion
    /// is free to read some of its source's fields and drop the rest, and the
    /// dropped ones look like keys nobody asked for. Consolidating removes the
    /// chance rather than documenting it.
    ///
    /// `bind` and `dscp` are `None` by JUDGEMENT, and spelled out rather than
    /// left to `..Default::default()`. A scouting socket is not built from a
    /// link locator, so no endpoint config carries either key, and upstream's
    /// counterpart reads neither -- its scouting sockets are the runtime
    /// orchestrator's rather than a udp link's. Writing them means the next key
    /// added to `McastSocketConfig` must be judged HERE, where a `..Default`
    /// would have it arrive silently as `None`.
    ///
    /// Gated on the UNION of its four consumers, derived from their own
    /// attributes (`scouting-active`, `scouting-responder`, and an
    /// `all(scouting-active, routing-peer)` that the first already covers)
    /// rather than copied from `socket` above: that one also carries an
    /// `all(test, zenoh-config)` arm, for a test this method has no counterpart
    /// to, and matching it would leave this dead code in exactly that build.
    ///
    /// `policy` is the node's snapshot: the joined scouting socket is bound as a link's joined
    /// half is, so the loopback and the interface rule reach it too.
    #[cfg(any(feature = "scouting-active", feature = "scouting-responder"))]
    pub(crate) fn as_socket_config(
        &self,
        policy: &wz::runtime_tokio::policy::SessionPolicy,
    ) -> wz::runtime_tokio::McastSocketConfig<'_> {
        wz::runtime_tokio::McastSocketConfig {
            iface: self.interface.as_deref(),
            ttl: self.ttl,
            extra_joins: &[],
            bind: None,
            dscp: None,
            loopback: policy.multicast_loopback(),
            link_requires_iface: policy.multicast_link_requires_iface(),
        }
    }
}

/// Parse the three `--scout-*` socket flags.
///
/// A malformed value ABORTS rather than degrading to the default group, for the
/// reason `--connect-retry` aborts: a node that silently keeps looking at
/// `224.0.0.224` after being told to look elsewhere discovers nothing and says
/// nothing about why, and there is no downstream symptom that names the cause.
pub(crate) fn parse_scout_socket(args: &[String]) -> Result<ScoutSocketArgs, String> {
    let address = match parse_pair(args, "--scout-addr") {
        None => None,
        // The config reader's own reading of the key, for the same reason it
        // refuses: zenoh types this key as a `SocketAddr`, so an address
        // without a port is a value neither implementation accepts.
        Some(raw) => match wz::runtime_tokio::config::scout_multicast_socket(Some(raw.as_str())) {
            Ok(socket) => Some(socket),
            Err(_) => {
                return Err(format!(
                    "--scout-addr: `{raw}` is not an <ip>:<port> socket \
                     (e.g. 224.0.0.224:7446)"
                ))
            }
        },
    };
    let interface = match parse_pair(args, "--scout-iface") {
        Some(v) if v.is_empty() => {
            return Err(String::from(
                "--scout-iface: an empty name selects no interface; omit the \
                 flag for zenoh's `auto`",
            ))
        }
        other => other,
    };
    let ttl = match parse_pair(args, "--scout-ttl") {
        None => None,
        Some(raw) => match raw.parse::<u32>() {
            Ok(v) => Some(v),
            Err(e) => {
                return Err(format!("--scout-ttl: `{raw}` is not a hop count ({e})"));
            }
        },
    };
    Ok(ScoutSocketArgs {
        address,
        interface,
        ttl,
    })
}

/// R2141 (open-debt item 223) — parse `--scout-autoconnect <roles>` and
/// `--scout-autoconnect-strategy <spec>` into the policy the multicast plane
/// installs.
///
/// `roles` is a comma-separated list of `router` / `peer` / `client`, and `none`
/// is the spelling of the EMPTY set — `autoconnect: []` is a real instruction
/// upstream (it is what a stock router resolves to) and an empty argv value is
/// not a thing an operator can type unambiguously. `strategy` is the spelling
/// `AutoConnectStrategies` renders and parses, so it accepts both `always` and
/// `to_router=always,to_peer=greater-zid`.
///
/// `Ok(None)` is "the operator did not ask for multicast autoconnect", which is
/// distinct from `Ok(Some(empty))`. A malformed value ABORTS, for the reason
/// `--scout-addr` aborts: a node that silently narrowed the policy it was given
/// dials fewer peers than the operator asked for and nothing downstream names
/// the cause.
///
/// The STRATEGY without the matcher is refused rather than ignored — the
/// discipline `--scout-timeout-ms requires --scout` set, and the same one this
/// module applies to the three socket flags. A tie-break for a policy that does
/// not exist is an instruction with no subject.
#[cfg(all(feature = "scouting-active", feature = "routing-peer"))]
pub(crate) fn parse_scout_autoconnect(
    args: &[String],
) -> Result<Option<crate::runner::ScoutAutoconnectArgs>, String> {
    use wz::runtime_tokio::routing_policy::{AutoConnectStrategies, WhatAmI, WhatAmIMatcher};

    let Some(roles) = parse_pair(args, "--scout-autoconnect") else {
        if parse_pair(args, "--scout-autoconnect-strategy").is_some() {
            return Err(String::from(
                "--scout-autoconnect-strategy requires --scout-autoconnect (a \
                 tie-break with no policy to break selects nothing)",
            ));
        }
        return Ok(None);
    };
    let mut matcher = WhatAmIMatcher::empty();
    if roles != "none" {
        for name in roles.split(',') {
            // Matched against `to_str`, the same way the config reader and the
            // `mode` key match, so the spellings cannot disagree.
            matcher = match [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
                .into_iter()
                .find(|w| w.to_str() == name)
            {
                Some(WhatAmI::Router) => matcher.router(),
                Some(WhatAmI::Peer) => matcher.peer(),
                Some(WhatAmI::Client) => matcher.client(),
                None => {
                    return Err(format!(
                        "--scout-autoconnect: `{name}` is not a role; expected a \
                         comma-separated list of `router` / `peer` / `client`, \
                         or `none`"
                    ))
                }
            };
        }
    }
    let strategy = match parse_pair(args, "--scout-autoconnect-strategy") {
        None => AutoConnectStrategies::default(),
        Some(spec) => AutoConnectStrategies::from_config_str(&spec)
            .map_err(|e| format!("--scout-autoconnect-strategy: `{spec}` {e}"))?,
    };
    Ok(Some(crate::runner::ScoutAutoconnectArgs {
        socket: parse_scout_socket(args)?,
        matcher,
        strategy,
    }))
}

// R121d interop-tuned session params. Values aligned to
// zenoh-pico 1.5.0 defaults so the AP demo can complete a real
// session handshake against `z_put -m client`:
//
//   - `version = 0x09` matches `Z_PROTO_VERSION` in
//     zenoh-pico/include/zenoh-pico/config.h.in:190. The earlier
//     0x05 value (carried from the R121b MVP) was tolerated by
//     unicast but is one revision behind; matching the upstream
//     constant is the textbook interop default.
//   - `seq_num_res = 2` / `req_id_res = 2` match
//     `Z_SN_RESOLUTION` / `Z_REQ_RESOLUTION` (both 0x02) in the
//     same config header. The earlier `0` value resolved to an
//     8-bit SN window (`_z_sn_max(0) = 127`,
//     zenoh-pico/src/transport/utils.c:24-29), which would have
//     wrapped sequence numbers within a few frames.
//   - `batch_size = 65535` lets zenoh-pico cap to its own
//     `Z_BATCH_UNICAST_SIZE` (2048 in the bundled CLI build per
//     target/zenoh-pico-build/CMakeCache.txt). The earlier `0`
//     value crashed zenoh-pico inside `__unsafe_z_prepare_wbuf`
//     because the negotiation in
//     zenoh-pico/src/transport/unicast/transport.c:135-136
//     takes `min(own, peer)` and a zero-sized wbuf segfaults on
//     the first `_z_wbuf_put` (this was the R121d immediate
//     crash root cause).
//
// R121f — `whatami` is now role-conditional. zenoh-pico's
// production-tested handshake pattern is `Client → Peer/Router`
// (e.g. `z_put -m client` → wz-ap-demo --listen), AND `Peer →
// Peer-with-listen-locator` is fragile in zenoh-pico 1.5.0
// without prior multicast scouting (peer-peer over unicast TCP
// only is not the well-trodden path upstream). The R121f
// initiator path therefore announces `Client` (wire whatami =
// `(0x04 >> 1) & 0x03 = 0x02`) so a zenoh-pico
// `-m peer -l <locator>` listener accepts it via the same
// well-tested code path that R121c/d exercised in reverse
// (`z_put -m client` → wz acceptor).
//
// The acceptor side keeps `whatami = Peer (0x02)` from R121b/c/d
// — the existing R121c/e tests rely on this. Splitting the
// constant on role honours both directions.
//
// `lease = 10s`, `zid = 4-byte demo constant` carry from R121b
// unchanged. Production AP deployment will source these from
// deploy.yaml once the topology-schema migration (R123b-pre
// carry) lands.
/// The session-init `whatami`-determining node kind. Distinct from [`Role`] (the
/// single-session `--listen`/`--connect` discriminator) because R311qa's `--router`
/// is a THIRD node kind that is not an Acceptor: it picks the Peer `whatami` like
/// an acceptor but is modelled as its own kind rather than borrowing
/// `Role::Acceptor` (whose `listen` payload `demo_session_init_params` never
/// reads). [`Role::node_kind`] maps the single-session roles onto this.
pub(crate) enum NodeKind {
    Acceptor,
    Initiator,
    /// Only meaningful when the peer-mesh mode is compiled in (R311qg). A peer
    /// both dials and accepts; like the router it announces the Peer `whatami`
    /// for now (a distinct WhatAmI refinement is a later atom).
    #[cfg(feature = "routing-peer")]
    Peer,
    /// The mesh node of `--client-node <listen>`: a client that listens as well as
    /// it dials, upstream's client with listen endpoints. It runs the peer's mesh
    /// and announces the Client `whatami`.
    #[cfg(feature = "routing-peer")]
    ClientNode,
    /// P4 §5.21 ACTIVATION — the router-hat node (`--router-hat`, and since
    /// R2886 also `--router`): the ONE demo kind that announces a TRUE wire
    /// [`WhatAmI::Router`], driving the dual-mesh `RouterForwarder`. It needs
    /// the real Router role so connecting peers classify it into their linkstate
    /// graph as a router and this node partitions its two meshes by peer role.
    /// (Until R2886 a separate star `Router` kind kept the Peer stand-in value.)
    #[cfg(feature = "router-hat-router")]
    RouterHat,
    /// R311y277 (§5.23 `adminspace-config-hotreload` ACTIVATION) — the
    /// storage-hosting node (`--storage-host <listen>`): a bare-Session admin host
    /// that live-spawns storages from a stock zenoh-pico client's config-writes and
    /// reflects `storage_manager` `Started` in its plugins admin leg. Announces the
    /// Peer `whatami` (its admin key is `@/<zid>/peer/...`); distinct from the other
    /// kinds because it hosts a per-client Session with a `RuntimeStorageManager`
    /// rather than a forwarder (the y239 forward's reserved run-mode).
    #[cfg(feature = "adminspace-config-hotreload")]
    StorageHost,
}

impl Role {
    pub(crate) fn node_kind(&self) -> NodeKind {
        match self {
            Role::Acceptor { .. } => NodeKind::Acceptor,
            Role::Initiator { .. } => NodeKind::Initiator,
        }
    }
}

/// R2886 (open-debt item 824) — `--router` is a SPELLING of `--router-hat`, and
/// this is the one place that says so: `main` applies it to the argv before
/// `--check-topology`, the config expansion or any mode branch reads a flag, so
/// every later reader sees one name for one mode.
///
/// Until R2886 `--router` was its own run-mode, a star concentrator that
/// announced the Peer wire value and forwarded single-hop through the
/// `RoutingForwarder`. The pin has no such mode (its hats are broker, client,
/// peer and router), and a stock config's `mode: router` already expanded to
/// `--router-hat`, so the flag named the router while running something else.
/// Rewriting the token here rather than teaching each reader a second name is
/// the point: the flag is enumerated by string in several places (the
/// run-mode role table, the phase and scouting checks), and a second name
/// would have to be added to every one of them and would be missed in one.
///
/// Only with `routing-router`: a build without it keeps refusing `--router` by
/// name, as `wz_router_without_feature_rejects_with_exit_2` requires.
#[cfg(feature = "routing-router")]
pub(crate) fn canonical_run_flags(argv: &[String]) -> Vec<String> {
    argv.iter()
        .map(|a| {
            if a == "--router" {
                String::from("--router-hat")
            } else {
                a.clone()
            }
        })
        .collect()
}

/// The wire role each run-mode flag announces, in the order `main` DISPATCHES
/// them — so the first entry a command line matches is the mode that command
/// line actually selects.
///
/// The flag names do not carry this and cannot be read for it: `--connect`
/// announces `client` while naming neither. [`demo_session_init_params`] is
/// where the decision is made; this is that decision as a table, so the two
/// callers who need it — the config expansion's `mode` verdict and the usage
/// text's own gate — read one answer instead of keeping two.
///
/// R2091 (open-debt item 508) — named this round because the expansion's `mode`
/// verdict became a COMPARISON. "Was a role flag emitted" is not the question an
/// operator asks; "did this node come up in the role my file named" is, and the
/// two differ whenever the endpoints select a mode in another role.
///
/// Gated like [`config_keys_the_demo_drops`], and for the same reason: both of
/// its readers are, so an ungated copy is dead code in a build without the
/// config reader.
#[cfg(feature = "zenoh-config")]
pub(crate) const RUN_MODE_ROLES: &[(&str, WhatAmI)] = &[
    // R2886 — no `--router` row: `main` canonicalises it to `--router-hat`
    // ([`canonical_run_flags`]) before anything reads the argv, so a table
    // entry for it could never match.
    ("--peer", WhatAmI::Peer),
    ("--client-node", WhatAmI::Client),
    ("--router-hat", WhatAmI::Router),
    ("--storage-host", WhatAmI::Peer),
    // The single-session roles, which `main` reaches last.
    ("--listen", WhatAmI::Peer),
    ("--connect", WhatAmI::Client),
    // Scouting is pre-session locator resolution; everything downstream of the
    // resolved string is the ordinary one-shot Initiator (`main.rs`).
    ("--scout", WhatAmI::Client),
];

/// R2883 / R2885 (open-debt item 825) — a node's identity: the configured
/// `--zid` when there is one, else a RANDOM 16-byte zid, as upstream draws one
/// when the config names no `id` (`commons/zenoh-config/src/lib.rs` @ `id: Option<ZenohId>,`,
/// resolved through `commons/zenoh-protocol/src/core/mod.rs` @ `impl Default for ZenohIdProto {`,
/// whose body is `Self::rand()`). Every run-mode resolves its zid here, ONCE,
/// and hands the one value to everything that announces it: the session
/// handshake ([`demo_session_init_params`] takes it as a parameter, so no
/// default exists to fall back to), and for the single-session modes also the
/// Scout frame and the advanced publisher's source id, which must name the
/// same identity the session opens with.
///
/// Until R2883 the mesh modes derived a 4-byte zid from a fixed prefix and the
/// listen PORT, so two hosts at the default 7447 shared an identity; until
/// R2885 every other mode (client, acceptor, star router, storage host) opened
/// with the constant `01020304`, so two wz clients of one zenohd router
/// collided and zenohd closed the second session.
///
/// An all-zero draw is redrawn: zero is not a valid zid (upstream's is a
/// `NonZeroU128`), and `Zid::from_slice` would read it as the empty zid. The
/// draw is returned in its CANONICAL length, trailing zero bytes dropped, which
/// is how upstream sizes a zid (`uhlc::ID::size()`, the significant bytes);
/// otherwise a draw ending in a zero byte would print and travel as 16 bytes
/// here and as 15 after any canonicalising hop.
pub(crate) fn resolve_node_zid(zid_override: Option<Vec<u8>>) -> std::io::Result<Vec<u8>> {
    use wz::runtime_tokio::session_glue::EntropySource;
    if let Some(zid) = zid_override {
        return Ok(zid);
    }
    let mut zid = [0u8; 16];
    while zid.iter().all(|&b| b == 0) {
        OsEntropy.try_fill_bytes(&mut zid).map_err(|_| {
            std::io::Error::other("wz-ap-demo: the OS entropy pool is unavailable to draw a zid")
        })?;
    }
    let significant = zid.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    Ok(zid[..significant].to_vec())
}

/// `--scout-timeout-ms` default: the TOTAL active-scouting budget in ms, spent
/// across repeated Scout cycles until a peer's Hello arrives.
///
/// Feature-uniform (NOT cfg'd on `scouting-active`), for the reason
/// [`LivelinessGetSpec::after_ms`] states for its own knob: the argv surface
/// must parse identically in the OFF build, where `--scout` is rejected with a
/// feature message rather than a parse error.
pub(crate) const DEFAULT_SCOUT_BUDGET_MS: u64 = 10_000;

/// R311y843 — the handshake values an operator can move, carried as ONE value
/// so that a further transport knob does not become a further parameter on
/// five run-mode signatures.
///
/// Both fields go on the WIRE: `batch_size` is the InitSyn's advertised TX
/// batch (the peer sizes its own buffer from it and the session negotiates the
/// min), `lease_ms` is the OpenSyn's lease (the peer's keepalive deadline for
/// this session). That is why they are settings the demo cannot keep to
/// itself: a node that ignores them is not merely locally misconfigured, it
/// tells the other end something the operator did not say.
///
/// [`Default`] is the pair the demo announced as literals before this type
/// existed, so a build with neither flag is byte-identical on the wire to the
/// one that came before it.
///
/// R2592 — the bundle also carries the per-link-kind socket configuration,
/// the third knob of the `transport/link` subtree this type was made to keep
/// off the run-mode signatures. Unlike the first two it is not on the wire: it
/// is applied to the sockets every dial and listen of a link kind opens, under
/// each locator's own options. It holds strings, so the type is `Clone` and no
/// longer `Copy`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TransportTuning {
    /// InitSyn `batch_size`. The `0`-unset sentinel is `SessionInitParams`'
    /// own; this type never produces it, since a `0` from a config file is
    /// refused by `ZenohNodeConfig::validate` before it reaches here.
    pub(crate) batch_size: u16,
    /// OpenSyn lease, in milliseconds.
    pub(crate) lease_ms: u64,
    /// `--sn-resolution <8bit|16bit|32bit|64bit>`: the width of the frame sequence numbers the
    /// InitSyn offers, which the session then negotiates down to the peer's. The build's
    /// `sn-resolution` policy unless given, 32 bits when the build states none.
    pub(crate) sn_resolution: wz::runtime_tokio::policy::SnResolution,
    /// R2592 — every `--link-config <kind>#<span>`, layered in argv order.
    pub(crate) link_defaults: wz::runtime_tokio::link_socket::LinkDefaults,
    /// R2925 — the per-priority queue sizes and the two congestion waits:
    /// `--tx-queue-size-<priority> <n>`, `--wait-before-drop-us <us>` and
    /// `--wait-before-close-us <us>`. Upstream's defaults unless given.
    pub(crate) tx_queue: wz::runtime_tokio::session_glue::TxQueueConf,
    /// `--rx-max-message-size <bytes>`: the largest message a session rejoins
    /// from fragments. Upstream's default unless given.
    pub(crate) link_rx: wz::runtime_tokio::session_glue::LinkRxConf,
    /// `--open-timeout-ms <ms>`: how long one open of an endpoint this node dials, its dial and
    /// its handshake, may take. Upstream's ten seconds unless given.
    pub(crate) open_timeout: std::time::Duration,
    /// `--stats-filters <list>`: the key expressions every session of the node
    /// counts payloads under (`stats/filters`). None unless given.
    pub(crate) stats_filters: wz::runtime_tokio::stats_registry::StatsKeyFilters,
    /// The snapshot of the node's policies ([`resolve_policy`]): every session the node opens is
    /// handed it, and the defaults above that a policy decides are taken from it.
    pub(crate) policy: wz::runtime_tokio::policy::SessionPolicy,
    /// The node's runtime limits: the build's ([`resolve_runtime_limits`]), or those a `--config`
    /// file's `zext/limits` states (`StockConfigExpansion::policies`), which `main` hands the
    /// tuning ([`Self::with_runtime_limits`]). The machines the node makes for itself, its clock
    /// and its resource snapshot, and every dial config it makes are handed them.
    pub(crate) runtime_limits: wz::runtime_tokio::limits::RuntimeLimits,
}

/// The snapshot of the policies of a demo node no `--config` file describes, and of the sessions
/// a sessions document runs, which has no `zext` member: zenoh's own values, the node standing in
/// for a zenoh one, read from zenoh's config and speaking zenoh's API. A node a file describes runs
/// under the snapshot the file's `zext` member resolved over those values
/// (`StockConfigExpansion::policies`), which `main` hands its tuning
/// ([`TransportTuning::from_argv_under`]) and its scouting sockets.
pub(crate) fn resolve_policy() -> wz::runtime_tokio::policy::SessionPolicy {
    wz::runtime_tokio::policy::SessionPolicy::of_original(
        wz::runtime_tokio::policy::Original::Zenoh,
    )
}

/// The runtime limits of a demo node no `--config` file describes: the build defaults. A node a
/// file describes runs under the limits the file's `zext` member resolved
/// (`StockConfigExpansion::policies`), which `main` hands its tuning
/// ([`TransportTuning::with_runtime_limits`]).
pub(crate) fn resolve_runtime_limits() -> wz::runtime_tokio::limits::RuntimeLimits {
    wz::runtime_tokio::limits::RuntimeLimits::defaults()
}

/// R2925 — the demo's flag for each priority's queue size, indexed by the
/// `Priority` wire byte (Control = 0 … Background = 7): the argv spelling of
/// `transport/link/tx/queue/size/<priority>`.
pub(crate) const TX_QUEUE_SIZE_FLAGS: [&str; 8] = [
    "--tx-queue-size-control",
    "--tx-queue-size-real-time",
    "--tx-queue-size-interactive-high",
    "--tx-queue-size-interactive-low",
    "--tx-queue-size-data-high",
    "--tx-queue-size-data",
    "--tx-queue-size-data-low",
    "--tx-queue-size-background",
];

impl Default for TransportTuning {
    fn default() -> Self {
        // A node no document describes resolves no limits: the build's are named.
        Self::of_snapshot(
            resolve_policy(),
            &wz::runtime_tokio::limits::SessionLimits::BUILD,
        )
    }
}

impl TransportTuning {
    /// What a node that names no transport flag runs with, under `policy` and `limits`, the
    /// snapshots of the node: the width it offers, the two policies its queues carry and the
    /// window of one of them are the snapshots'.
    pub(crate) fn of_snapshot(
        policy: wz::runtime_tokio::policy::SessionPolicy,
        limits: &wz::runtime_tokio::limits::SessionLimits,
    ) -> Self {
        Self {
            batch_size: 65535,
            lease_ms: 10_000,
            sn_resolution: policy.sn_resolution(),
            link_defaults: Default::default(),
            tx_queue: wz::runtime_tokio::session_glue::TxQueueConf::of_snapshot(&policy, limits),
            link_rx: Default::default(),
            open_timeout: wz::runtime_tokio::session_open::OPEN_TIMEOUT,
            stats_filters: Default::default(),
            policy,
            runtime_limits: resolve_runtime_limits(),
        }
    }

    /// `self` whose node runs under `limits`, the runtime limits its creator resolved
    /// (builder): what `main` hands the tuning of a node a `--config` file describes.
    pub(crate) fn with_runtime_limits(
        mut self,
        limits: wz::runtime_tokio::limits::RuntimeLimits,
    ) -> Self {
        self.runtime_limits = limits;
        self
    }

    /// Read `--batch-size <n>` / `--lease-ms <n>` off the command line.
    ///
    /// Both are the argv shape a stock zenoh config expands into, and both are
    /// equally usable by hand — that is the point of the expansion, and the
    /// reason the config does not reach past the command line into this
    /// struct.
    ///
    /// A malformed value is an ERROR rather than a silent fallback to the
    /// default: the operator asked for a specific wire announcement, and
    /// announcing a different one because their digits were unparseable is the
    /// failure this whole round exists to remove.
    ///
    /// The node's snapshot is the demo's own ([`resolve_policy`]); `main` reads the tuning
    /// through [`Self::from_argv_under`] with the snapshot its `--config` file resolved, so only
    /// the tests read the tuning this way.
    #[cfg(test)]
    pub(crate) fn from_argv(rest: &[String]) -> Result<Self, String> {
        Self::from_argv_under(
            rest,
            resolve_policy(),
            &wz::runtime_tokio::limits::SessionLimits::BUILD,
        )
    }

    /// `from_argv` under `policy` and `limits`, the node's snapshots: the tuning starts from
    /// [`Self::of_snapshot`], so the defaults a policy decides and [`Self::policy`] are the
    /// snapshot's, and every session the node opens is handed it.
    pub(crate) fn from_argv_under(
        rest: &[String],
        policy: wz::runtime_tokio::policy::SessionPolicy,
        limits: &wz::runtime_tokio::limits::SessionLimits,
    ) -> Result<Self, String> {
        let mut out = Self::of_snapshot(policy, limits);
        if let Some(v) = parse_pair(rest, "--batch-size") {
            out.batch_size = v
                .parse::<u16>()
                .map_err(|_| format!("--batch-size expects 1..=65535 (a u16), got '{v}'"))?;
            if out.batch_size == 0 {
                return Err(String::from(
                    "--batch-size 0 would advertise a zero-byte TX batch",
                ));
            }
        }
        if let Some(v) = parse_pair(rest, "--lease-ms") {
            out.lease_ms = v
                .parse::<u64>()
                .map_err(|_| format!("--lease-ms expects milliseconds, got '{v}'"))?;
            if out.lease_ms == 0 {
                return Err(String::from(
                    "--lease-ms 0 would announce a lease that is already expired",
                ));
            }
        }
        if let Some(v) = parse_pair(rest, "--sn-resolution") {
            out.sn_resolution = wz::runtime_tokio::policy::SnResolution::from_zenoh_name(&v)
                .ok_or_else(|| {
                    format!("--sn-resolution expects 8bit, 16bit, 32bit or 64bit, got '{v}'")
                })?;
        }
        // R2925 — a size outside upstream's `1..=16` is refused, as upstream's
        // config refuses it; the waits take any microsecond count the queue's own
        // rule allows. Both are judged by that rule once every flag is read
        // (`TxQueueConf::validate`, below).
        for (byte, flag) in TX_QUEUE_SIZE_FLAGS.iter().enumerate() {
            if let Some(v) = parse_pair(rest, flag) {
                out.tx_queue.sizes[byte] = v.parse::<usize>().map_err(|_| {
                    format!("{flag} expects a queue size in 1..=16 batches, got '{v}'")
                })?;
            }
        }
        if let Some(v) = parse_pair(rest, "--wait-before-drop-us") {
            out.tx_queue.wait_before_drop_us = v
                .parse::<u64>()
                .map_err(|_| format!("--wait-before-drop-us expects microseconds, got '{v}'"))?;
        }
        if let Some(v) = parse_pair(rest, "--max-wait-before-drop-fragments-us") {
            out.tx_queue.max_wait_before_drop_fragments_us = v.parse::<u64>().map_err(|_| {
                format!("--max-wait-before-drop-fragments-us expects microseconds, got '{v}'")
            })?;
        }
        if let Some(v) = parse_pair(rest, "--wait-before-close-us") {
            out.tx_queue.wait_before_close_us = v
                .parse::<u64>()
                .map_err(|_| format!("--wait-before-close-us expects microseconds, got '{v}'"))?;
        }
        if let Some(v) = parse_pair(rest, "--tx-batching") {
            out.tx_queue.batching = match v.as_str() {
                "true" => true,
                "false" => false,
                _ => return Err(format!("--tx-batching expects true or false, got '{v}'")),
            };
        }
        if let Some(v) = parse_pair(rest, "--tx-batching-time-limit-ms") {
            out.tx_queue.batching_time_limit_us = v
                .parse::<u64>()
                .ok()
                .and_then(|ms| ms.checked_mul(1_000))
                .ok_or_else(|| {
                    format!("--tx-batching-time-limit-ms expects milliseconds, got '{v}'")
                })?;
        }
        if let Some(v) = parse_pair(rest, "--tx-queue-allocation") {
            out.tx_queue.allocation =
                wz::runtime_tokio::session_glue::QueueAllocation::from_zenoh_name(&v).ok_or_else(
                    || format!("--tx-queue-allocation expects init or lazy, got '{v}'"),
                )?;
        }
        // The queue as the flags left it, under the window the snapshot's
        // `tx-no-progress-deadline` gives it: a total wait shorter than that window
        // would make the window a bound that never comes first.
        out.tx_queue.validate().map_err(|refused| {
            use wz::runtime_tokio::session_glue::TxQueueConfError;
            match refused {
                TxQueueConfError::SizeOutOfRange(size) => format!(
                    "{} expects a queue size in 1..=16 batches, got '{}'",
                    TX_QUEUE_SIZE_FLAGS[usize::from(size.priority_byte)],
                    size.size
                ),
                TxQueueConfError::NoProgressWindow {
                    window_us,
                    total_us,
                } => format!(
                    "--wait-before-close-us {total_us} is shorter than the {window_us} us \
                     window the tx-no-progress-deadline policy holds a blocking message to"
                ),
            }
        })?;
        if let Some(v) = parse_pair(rest, "--open-timeout-ms") {
            out.open_timeout = std::time::Duration::from_millis(
                v.parse::<u64>()
                    .map_err(|_| format!("--open-timeout-ms expects milliseconds, got '{v}'"))?,
            );
        }
        if let Some(v) = parse_pair(rest, "--rx-max-message-size") {
            out.link_rx.max_message_size = v
                .parse::<usize>()
                .map_err(|_| format!("--rx-max-message-size expects bytes, got '{v}'"))?;
        }
        if let Some(v) = parse_pair(rest, "--rx-buffer-size") {
            let bytes = v
                .parse::<usize>()
                .map_err(|_| format!("--rx-buffer-size expects bytes, got '{v}'"))?;
            // A build whose links read into the node's one table has no per-link pool to size,
            // so a size other than the default is an instruction it would only drop.
            if !wz::runtime_tokio::frame_arena::LINK_RX_POOLED_PER_LINK
                && bytes != out.link_rx.buffer_size
            {
                return Err(String::from(
                    "--rx-buffer-size: this build reads every link into the node's shared RX \
                     table (runtime-zero-copy) and has no per-link pool to size",
                ));
            }
            out.link_rx.buffer_size = bytes;
        }
        // R2592 — `<kind>#<span>`, the shape upstream gives each link kind's
        // configuration: a parameter span keyed by the kind. A refusal names the
        // flag occurrence, since several may be given.
        for value in parse_pairs(rest, "--link-config") {
            use wz::runtime_tokio::link_socket::{LinkDefaultsError, LinkKind};
            let Some((kind, span)) = value.split_once('#') else {
                return Err(format!(
                    "--link-config expects <kind>#<key=value;...>, got '{value}'"
                ));
            };
            let Some(kind) = LinkKind::from_scheme(kind) else {
                let carried: Vec<&str> = LinkKind::ALL.iter().map(|k| k.scheme()).collect();
                return Err(format!(
                    "--link-config '{value}': zenoh carries no per-link configuration for \
                     `{kind}` (these kinds have one: {})",
                    carried.join(", ")
                ));
            };
            out.link_defaults
                .set(kind, span)
                .map_err(|e: LinkDefaultsError| format!("--link-config '{value}': {e}"))?;
        }
        // `stats/filters`: a JSON5 list of key expressions. A build that counts
        // no stats refuses one rather than starting without it.
        if let Some(text) = parse_pair(rest, "--stats-filters") {
            let refused = || format!("--stats-filters {text:?} must be a list of key expressions");
            let keys: Vec<String> = match wz::runtime_tokio::json5::parse(&text) {
                Ok(wz::runtime_tokio::json5::Json5Value::Array(items)) => items
                    .into_iter()
                    .map(|item| match item {
                        wz::runtime_tokio::json5::Json5Value::String(key)
                            if wz::runtime_tokio::keyexpr_canon::validate_keyexpr(&key).is_ok() =>
                        {
                            Ok(key)
                        }
                        _ => Err(refused()),
                    })
                    .collect::<Result<_, _>>()?,
                _ => return Err(refused()),
            };
            if !keys.is_empty() && !wz::runtime_tokio::node_stats::stats_compiled() {
                return Err(format!(
                    "--stats-filters {text:?}: {}",
                    wz::runtime_tokio::stats_registry::StatsKeyFiltersError::NotInBuild
                ));
            }
            out.stats_filters = wz::runtime_tokio::stats_registry::StatsKeyFilters::new(keys)
                .map_err(|e| format!("--stats-filters {text:?}: {e}"))?;
        }
        Ok(out)
    }
}

/// R2112 (open-debt items 102 + 210) — `--timestamping <true|false>`: whether
/// THIS node timestamps the data messages it relays that arrive without one.
///
/// The argv shape `timestamping/enabled` expands into, and — like
/// [`TransportTuning`] — equally usable by hand: the config expansion reaches
/// the command line and stops there, so nothing in this binary has two ways to
/// learn the same fact.
///
/// `None` means the operator said nothing, which is NOT the same as `false`:
/// zenoh's shipped map is per-role (`{ router: true, peer: false, client:
/// false }`, `DEFAULT_CONFIG.json5:206`), so silence resolves differently for a
/// `--router-hat` than for a `--peer` and only [`Self::map_for`] knows which.
/// Collapsing the silence to a boolean here would make a router stop stamping
/// the moment anyone passed the struct around.
#[derive(Clone, Copy, Default)]
pub(crate) struct NodeTimestamping {
    /// The operator's answer for the role this node plays, or `None` when they
    /// gave none.
    stated: Option<bool>,
    /// R2626 — the operator's answer for
    /// `timestamping.drop_future_timestamp`, or `None` for upstream's `false`.
    /// A separate `Option` from [`Self::stated`] because the two keys are
    /// independent: a document may state either, both, or neither.
    ///
    /// ⚠ PRESENT ONLY WHERE A FORWARDER CAN ACT ON IT, and the union is exact
    /// rather than guessed: the two consumers are `run_peer_until`
    /// (`routing-peer`) and `run_router_hat_until` (`router-hat-router`). On the
    /// default feature set `-D warnings` called this field dead and the accessor
    /// unused, which is the build telling the truth — storing a knob a binary
    /// cannot act on is the shape R2621 was bitten by. The argv is still
    /// VALIDATED on every build; see [`Self::from_argv`].
    #[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
    drop_future: Option<bool>,
}

impl NodeTimestamping {
    /// Read `--timestamping <true|false>` off the command line.
    ///
    /// A malformed value is an ERROR rather than a silent fallback, for
    /// [`TransportTuning::from_argv_under`]'s reason: the operator asked for a
    /// specific stamping policy, and quietly running the other one is exactly
    /// the failure the config expansion exists to remove. `true` / `false` are
    /// the only spellings, because they are the two json5 spellings the key
    /// itself has.
    pub(crate) fn from_argv(rest: &[String]) -> Result<Self, String> {
        let stated = match parse_pair(rest, "--timestamping") {
            None => None,
            Some(v) if v == "true" => Some(true),
            Some(v) if v == "false" => Some(false),
            Some(v) => return Err(format!("--timestamping expects true or false, got '{v}'")),
        };
        // R2626 — `--drop-future-timestamp`, the section's SECOND key. Parsed
        // here rather than as its own type because upstream puts both under one
        // `timestamping { .. }` section, and splitting them in the demo would
        // make the run-mode plumbing carry two things a config document carries
        // as one.
        let drop_future = match parse_pair(rest, "--drop-future-timestamp") {
            None => None,
            Some(v) if v == "true" => Some(true),
            Some(v) if v == "false" => Some(false),
            Some(v) => {
                return Err(format!(
                    "--drop-future-timestamp expects true or false, got '{v}'"
                ))
            }
        };
        // ⚠ VALIDATED IN EVERY BUILD, STORED ONLY WHERE SOMETHING READS IT.
        // Both halves are deliberate. Refusing a malformed spelling
        // unconditionally is what `--timestamping` already does, and a build
        // that silently accepted `--drop-future-timestamp yes` would be the
        // quiet fallback this parser exists to remove. Storing it where no
        // forwarder exists would be the opposite error.
        #[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
        {
            Ok(Self {
                stated,
                drop_future,
            })
        }
        #[cfg(not(any(feature = "routing-peer", feature = "router-hat-router")))]
        {
            let _ = drop_future;
            Ok(Self { stated })
        }
    }

    /// R2626 — the `timestamping.drop_future_timestamp` this node runs with.
    ///
    /// ⚠ NOT role-resolved, and that asymmetry is upstream's rather than a
    /// simplification: `enabled` is a `ModeDependentValue<bool>` (hence
    /// [`Self::map_for`] taking a `whatami`), while `drop_future_timestamp` is a
    /// plain `Option<bool>` read once. Silence means upstream's shipped `false`.
    ///
    /// Gated with the field it reads — see [`Self::drop_future`].
    #[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
    pub(crate) fn drop_future_timestamp(self) -> bool {
        self.drop_future.unwrap_or(false)
    }

    /// The operator's answer for the role this node plays, `None` when they gave none.
    #[cfg(feature = "engine-coop")]
    pub(crate) fn stated(self) -> Option<bool> {
        self.stated
    }

    /// The `timestamping.enabled` map a node of role `whatami` should run with.
    ///
    /// Silence yields zenoh's shipped map verbatim; a stated value overrides
    /// only THIS role's entry, so the other two keep upstream's answer — the
    /// document resolved its key against one role and made no claim about the
    /// rest (see
    /// [`TimestampingEnabled::with_role`](wz::runtime_tokio::node_clock::TimestampingEnabled::with_role)).
    pub(crate) fn map_for(
        self,
        whatami: WhatAmI,
    ) -> wz::runtime_tokio::node_clock::TimestampingEnabled {
        let shipped = wz::runtime_tokio::node_clock::TimestampingEnabled::default();
        match self.stated {
            Some(on) => shipped.with_role(whatami, on),
            None => shipped,
        }
    }
}

/// R311y820 — FALLIBLE, because the cookie signing key is now drawn from OS
/// entropy rather than written as a literal, and there is no honest way to
/// absorb an entropy failure into a key. A host that cannot obtain entropy at
/// startup cannot serve an acceptor securely, so the caller declines to build
/// the bundle rather than opening one whose cookie MAC anybody can forge.
/// The error is `io::Error` rather than the port's own
/// [`EntropyUnavailable`](wz::runtime_tokio::session_glue::EntropyUnavailable)
/// because all five callers sit in `io::Result<()>` run-mode bodies; mapping
/// once here beats five `map_err`s, and a binary that cannot reach the OS
/// entropy pool is reporting an environment fault, which is what `io::Error`
/// names.
pub(crate) fn demo_session_init_params(
    kind: NodeKind,
    // R2885 — the node's identity, resolved once by the caller through
    // [`resolve_node_zid`]. A parameter rather than a default so that no
    // run-mode can open a session under an identity it did not choose.
    zid: Vec<u8>,
    tuning: &TransportTuning,
) -> std::io::Result<SessionInitParams> {
    let whatami = match kind {
        NodeKind::Acceptor => WhatAmI::Peer, // R121b/c/d/e baseline
        // R2886 — no star `Router` kind any more: `--router` is `--router-hat`,
        // which announces the true Router value below. The star mode kept the
        // Peer stand-in "until a later refinement" (R311qa); the refinement is
        // that the router is the router hat.
        // A hold-only mesh peer announces Peer too (whatami refinement later).
        #[cfg(feature = "routing-peer")]
        NodeKind::Peer => WhatAmI::Peer,
        #[cfg(feature = "routing-peer")]
        NodeKind::ClientNode => WhatAmI::Client,
        // P4 §5.21 ACTIVATION — the router-hat node announces the TRUE Router
        // wire value (0b00), so a connecting peer's linkstate graph tags it as a
        // router and this node's RouterForwarder partitions faces by role. This
        // is the first wz run-mode to present WhatAmI::Router on the wire.
        #[cfg(feature = "router-hat-router")]
        NodeKind::RouterHat => WhatAmI::Router,
        // R311y277 — the storage host announces Peer, so its admin key is
        // `@/<zid>/peer/...` (the surface a pico z_get / z_put addresses).
        #[cfg(feature = "adminspace-config-hotreload")]
        NodeKind::StorageHost => WhatAmI::Peer,
        NodeKind::Initiator => WhatAmI::Client, // R121f initiator path
    };
    session_init_params_for(whatami, session_zid_of(&zid)?, tuning)
}

/// The one place a demo node's zid is refused: an operator's `--zid` is read by the zenoh text
/// rule, and a session is not opened on bytes the INIT cannot carry or that name no node.
pub(crate) fn session_zid_of(zid: &[u8]) -> std::io::Result<SessionZid> {
    SessionZid::new(zid).map_err(|refused| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("wz-ap-demo: {refused}"),
        )
    })
}

/// Open-debt item 900 — the session bundle for a role named directly rather
/// than through a run-mode's [`NodeKind`]: a `--sessions` document states each
/// session's `mode` itself, and a unicast PEER session may dial, which no
/// single-session kind does. Everything but the role is
/// [`demo_session_init_params`]'s, because that function is this one.
pub(crate) fn session_init_params_for(
    whatami: WhatAmI,
    zid: SessionZid,
    tuning: &TransportTuning,
) -> std::io::Result<SessionInitParams> {
    Ok(SessionInitParams {
        whatami,
        zid,
        // The width the operator offered, which the session negotiates down to the peer's.
        seq_num_res: tuning.sn_resolution,
        // Upstream exposes no key for the request-id width: its half of `Resolution` is always
        // the width of a `u32` request id.
        req_id_res: 2,
        // R311y843 — the two handshake fields an operator's stock zenoh config
        // can move. They were literals here until the config reader had a way
        // to reach them, which meant `--config` reported
        // `transport/link/tx/lease` as honoured and the node then announced
        // this ten-second one.
        batch_size: tuning.batch_size,
        lease_ms: tuning.lease_ms,
        // The cadence the demo's sessions have always kept, which the router's capacity model
        // is calibrated on; the key `transport/link/tx/keep_alive` is the C ABI session's.
        keep_alive: wz::runtime_tokio::session_glue::KeepAliveConf::default(),
        // R2925 — the queue sizes and congestion waits the operator gave.
        tx_queue: tuning.tx_queue,
        // And the largest message its sessions rejoin from fragments.
        link_rx: tuning.link_rx,
        initial_sn: 0,
        cookie: Vec::new(),
        // R311y820 — DRAWN, not a literal. This site carried a 32-byte `0xAB`
        // constant with a comment promising that a
        // production deployment "MUST supply real per-process entropy via
        // `SigningKey::new_random()`" — a method R311ei had already removed,
        // so the note named a symbol that no longer existed and nothing ever
        // supplied the entropy. The key of every acceptor this binary opened
        // was therefore a literal in a public repository.
        // The node's snapshot, which the queue and the width above were made from.
        policy: tuning.policy,
        limits: wz::runtime_tokio::limits::SessionLimits::BUILD,
        cookie_signing_key: SigningKey::from_entropy(&mut OsEntropy)
            .map_err(|e| {
                std::io::Error::other(format!(
                    "no OS entropy for the cookie signing key ({e}); refusing to open a \
                 session whose anti-amplification cookie anybody could forge"
                ))
            })?
            .into(),
        region: None,
    })
}

/// R311y345 — the publisher's `--publish` bundle. Was a bare
/// `(String, PushOperation, Option<u64>)` tuple threaded through `run_demo` and
/// `spawn_tasks`; `--publish-after-ms` would have made it a second consecutive
/// `Option<u64>`, distinguishable only by position at every call site. Named
/// per the sibling idiom here ([`DeclareEmitSpec`], [`QueryRoleSpec`],
/// [`RemoteLogSpec`], [`ReplyConsumerSpec`]) instead.
pub(crate) struct PublisherSpec {
    /// `--publish <keyexpr>` — the literal the burst emits on.
    pub(crate) keyexpr: String,
    /// `--value <text>` (Put) or `--delete` (Del).
    pub(crate) operation: PushOperation,
    /// `--declare-id <id>` — when set, a DeclKexpr preamble maps `id -> keyexpr`
    /// and the burst emits aliased Pushes carrying only the id. The id is the
    /// wire's `ExprId`, sixteen bits.
    pub(crate) declare_id: Option<u16>,
    /// `--publish-after-ms <ms>` — hold the burst this long AFTER Established,
    /// leaving the line idle. The ordering a foreign peer needs to witness
    /// `transport-keepalive`: past the adopted lease, a peer expires a silent
    /// line, so a Push that still lands proves the KeepAlive held it open.
    pub(crate) publish_after_ms: Option<u64>,
    /// `--batch` — wrap the burst in a TX batching window (`zp_start_batching` /
    /// `zp_batch_stop` parity), so every Push rides ONE frame as a message chain
    /// instead of one frame each. The shape a foreign peer needs to witness
    /// `transport-batching`: surfacing every Push proves it walked the chain to
    /// the end.
    pub(crate) batch: bool,
    /// `--matching-log` — declare a `Publisher` on `keyexpr` plus a
    /// `Publisher::declare_matching_listener`, and log every matching-status
    /// TRANSITION it reports.
    ///
    /// The ordering a FOREIGN peer needs to witness `session-matching`: the
    /// transitions are caused entirely by the remote's own
    /// `Declare(DeclSubscriber)` / `Declare(UndeclSubscriber)`, so a pico
    /// `z_sub` arriving and leaving drives both edges without wz touching the
    /// wire. Registration itself never fires (pico transition-only), which is
    /// why the listener is installed PRE-DRIVE, before any inbound Declare can
    /// be dispatched.
    ///
    /// Binds to the atom's OWN gated code: `Publisher::declare_matching_listener`
    /// is `#[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]`
    /// and rejects typed with the feature off. Its sibling
    /// `Publisher::get_matching_status` is gated on `declare-subscriber` ALONE, so
    /// polling would NOT bind the claim to `session-matching`.
    ///
    /// ⚠ R2578 — THAT LAST SENTENCE IS NO LONGER TRUE BEHIND A ROUTER, and
    /// `--matching-poll` below exists because of it. The registry the poll reads
    /// is filled by declarations a neighbour forwards only to a face that asked,
    /// and since R2577 the Interest doing the asking is emitted from
    /// `Session::declare_publisher` under
    /// `cfg(all(session-matching, declare-interest))`. So with `session-matching`
    /// off nothing asks, the remote half stays empty behind a router, and the
    /// poll's verdict DOES depend on the atom's own gated code.
    pub(crate) matching_log: bool,
    /// `--matching-poll` — declare a `Publisher` on the publish keyexpr and POLL
    /// `Publisher::get_matching_status` on a cadence, logging each verdict
    /// CHANGE. The twin of `--matching-log`, and deliberately a separate knob
    /// rather than a mode of it: the listener reports TRANSITIONS the peer
    /// causes, while the poll reports what a caller would see asking cold, which
    /// is the half the §5.4 residual named.
    ///
    /// ⚠ ITS ANTI-VACUITY LINE CANNOT BE A `cfg!` HERE. This crate declares no
    /// `session-matching` feature — it forwards `wz/preset-ap-*` while the gate
    /// lives on `wz-runtime-tokio` — so `cfg!(feature = "session-matching")`
    /// written in this crate is FALSE on every build, including one that carries
    /// the capability. The task asks `session_matching_compiled()` instead,
    /// which is the crate that owns the gate answering for itself.
    ///
    /// WHY THE POLL NEEDS THAT LINE AND THE LISTENER DOES NOT:
    /// `declare_matching_listener` is typed-rejected with the feature off, so a
    /// listener fixture tells "absent" from "not yet" by the `Err` alone.
    /// `get_matching_status` is gated on `declare-subscriber` alone and answers
    /// `false` in both cases, so without the build being reported a feature-off
    /// run and a transition-never-happened run are the same timeout.
    pub(crate) matching_poll: bool,
}

/// R121k-5 / R311oy — bundle of declare-emit keyexprs the demo emits once the
/// session reaches Established. Holds `--declare-token` (the high-level
/// [`wz::runtime_tokio::session::Session::declare_token`] RAII liveliness
/// token) and `--liveliness-subscribe`. The former `--declare-subscriber` /
/// `--declare-queryable` raw-emit fields were retired in R311oy: `--key` /
/// `--queryable` now declare a ROUTED subscriber / queryable through the real
/// `Session::declare_{subscriber, queryable}` path (R311ou / R311ow), handled
/// in `install_session_handles` rather than the raw `send_declare_*` emit here.
pub(crate) struct DeclareEmitSpec {
    /// `--aggregation-subscribers` / `--aggregation-publishers`: the aggregates the session
    /// declares its subscribers and publishers under ([`declaration_aggregation_flags`]).
    pub(crate) aggregation: wz::runtime_tokio::declaration_aggregation::DeclarationAggregation,
    pub(crate) token_keyexpr: Option<String>,
    /// R280 — optional `--liveliness-subscribe <keyexpr>` payload.
    /// When `Some`, the demo calls
    /// [`wz::runtime_tokio::session::Session::declare_liveliness_subscriber`]
    /// once before the drive_session loop starts; the returned RAII
    /// handle lives at `run_demo` scope so `Drop` emits
    /// `Interest(Final)` when the demo terminates. Separate from
    /// `token_keyexpr` (which declares a
    /// [`wz::runtime_tokio::session::LivelinessToken`] on the
    /// peer-facing side) because a single demo instance can act as
    /// token publisher + token subscriber simultaneously on a wz↔wz
    /// round-trip.
    /// R311y791 — REPEATABLE. One subscriber is declared per entry, in argv
    /// order, all on the SAME session. Empty = no liveliness subscriber, which
    /// is what the absent flag used to mean as `None`.
    ///
    /// It became a list for a witness that needs exactly two on one session:
    /// a zenoh router answers a second CURRENT token interest from the same
    /// face with the id it already used for that resource (`make_token_id`
    /// reuses `local_tokens[res]` whenever the mode is future-bearing,
    /// `zenoh/src/net/routing/hat/router/token.rs` @ `router_tokens`), so wz's
    /// own first-declaration-wins
    /// guard drops the reply and the second subscriber is served entirely by
    /// the local replay (R311y790).
    pub(crate) liveliness_subscriber_keyexpr: Vec<String>,
    /// R311y775 — `--querier-matching-log <keyexpr>`: declare a
    /// [`wz::runtime_tokio::session::Querier`] on `keyexpr` plus a
    /// `Querier::declare_matching_listener`, and log every matching-status
    /// TRANSITION it reports.
    ///
    /// The QUERYABLE-plane twin of `--matching-log`, and a SEPARATE knob rather
    /// than a mode of it: the two watch different registries
    /// (`RemoteSubscriberRegistry` vs `RemoteQueryableRegistry`), are gated on
    /// different features (`declare-subscriber` vs `declare-queryable`), and are
    /// driven by different foreign processes (a pico `z_sub` vs a pico
    /// `z_queryable`). Folding them into one flag would make a run that proves
    /// one look like a run that proves both.
    ///
    /// Valued rather than bare because it does NOT ride the publisher: a querier
    /// carries its own keyexpr, so `--publish` is not a precondition here the way
    /// it is for `--matching-log`.
    ///
    /// Deliberately NOT cfg-gated, for the same reason as `--matching-log`: the
    /// `session-matching`-OFF build must reach the same path and surface the
    /// typed reject, because that arm is the anti-vacuity twin.
    pub(crate) querier_matching_log_keyexpr: Option<String>,
    /// R311y798 — `--querier-matching-all-complete`: declare a SECOND querier
    /// on the very same `--querier-matching-log` keyexpr, differing in exactly
    /// one thing — its target is `QueryTarget::AllComplete` (a code span: this
    /// crate does not depend on wz-session-core directly, so the path is not a
    /// link it can resolve) — and log its transitions under a DISTINCT prefix.
    ///
    /// A bare companion of `--querier-matching-log` rather than a keyexpr of
    /// its own, and that is the whole point: the two queriers must be
    /// incapable of differing in anything but the target, because the claim
    /// this flag exists to witness is "the SAME foreign declaration is
    /// accepted by one and refused by the other". Giving it its own keyexpr
    /// would let a fixture pass on a keyexpr mismatch.
    ///
    /// The log prefix is `QUERIER ALLCOMPLETE MATCHING STATUS`, which contains
    /// neither `QUERIER MATCHING STATUS` nor is contained by it — so neither
    /// plane's grep can be satisfied by the other's line. That non-containment
    /// is checked by eye here because it is the property the fixture rests on:
    /// `--matching-log`'s own prefix is a substring of the querier's, and only
    /// the keyexpr in the pattern keeps those two apart.
    ///
    /// Deliberately NOT cfg-gated, same terms as its companion: a
    /// `query-target`-OFF build must reach the same path, where
    /// `effective_target` returns `None` and the AllComplete querier degrades
    /// into an ordinary one. A fixture that sees both prefixes report the same
    /// verdict has found exactly that build.
    pub(crate) querier_matching_all_complete: bool,
    /// R311ph — `--liveliness-subscribe-history`: declare the liveliness
    /// subscriber with `history = true` so the peer/router replays the CURRENT
    /// alive tokens on subscription (not just future declares). This makes an
    /// observer order-independent of when the token was declared — the fix for
    /// the leg-7 interop ordering race (a late-arriving `history = false`
    /// subscriber would miss an already-alive token).
    pub(crate) liveliness_subscriber_history: bool,
    /// R311y791 — `--liveliness-subscribe-on-sample <keyexpr>`: declare ONE
    /// more liveliness subscriber (always `history = true`) from inside the
    /// first subscriber's callback, the moment a `Put` proves this session
    /// already knows a token.
    ///
    /// Separate from the repeatable `--liveliness-subscribe` because the two
    /// differ in WHEN, and when is the whole observable: subscribers named by
    /// that flag are declared before the session is driven, so their
    /// `peer_token_table` is empty and there is nothing to replay. This one is
    /// declared after, which is the only arrangement in which the R311y790
    /// declare-time replay is the thing under test.
    pub(crate) liveliness_subscriber_on_sample: Option<String>,
    /// R311y442 — `--advanced-subscribe <keyexpr>`: declare an
    /// `wz::runtime_tokio::AdvancedSubscriber` with a STARTUP HISTORY GET, so a
    /// subscriber that joins after a publisher has already published recovers the
    /// cached samples from that publisher's `@adv` cache. Feature-uniform (always
    /// parsed) on the same terms as `namespace` / `lowlatency`: `None` without the
    /// flag OR when built without the `advanced` feature, in which case the flag is
    /// inert and `install_session_handles` says so on stderr rather than declaring
    /// a plain subscriber that would silently look like a working history.
    pub(crate) advanced_subscriber_keyexpr: Option<String>,
    /// R311y442 — `--history-max <N>`: the `_max=N` cap on the startup history GET
    /// (`HistoryConfig::max_samples`). `None` leaves the GET uncapped, which is
    /// the zenoh default. Only read when `advanced_subscriber_keyexpr` is `Some`.
    pub(crate) advanced_history_max: Option<usize>,
    /// R311y442 — `--history-max-age <secs>`: the `_time=[now(-secs)..]` age bound
    /// on the startup history GET (`HistoryConfig::max_age`).
    ///
    /// It exists to make the LIST SEPARATOR observable from outside, which no
    /// other knob can do. `_anyke` is provable with a single-parameter selector,
    /// but `;`-vs-`&` only shows up once a selector carries TWO parameters: under
    /// the `&` spelling a real zenoh cache reads `_max=2&_time=[..]` as one
    /// parameter keyed `_max` whose value fails to parse, drops the cap, and
    /// replies with its WHOLE ring. So `--history-max 2 --history-max-age N`
    /// against a 5-sample foreign cache answers 2 when the dialect is right and 5
    /// when it is wrong — a foreign witness for the separator, not just a unit test.
    pub(crate) advanced_history_max_age: Option<f64>,
    /// R311y443 — `--advanced-recovery`: arm SAMPLE-DRIVEN retransmission on the
    /// advanced subscriber (`RecoveryConfig::sample_driven`). Off by default,
    /// which is zenoh's default too — `.recovery()` is opt-in there as well.
    ///
    /// The flag is what makes the recovery path's RED/GREEN twin a one-argument
    /// difference. With it, a forward gap is buffered and back-filled by an
    /// `_sn=last+1..` GET; without it the same gap reports a `Miss` and delivers
    /// past the hole. Two runs of one binary over one fixture therefore separate
    /// "the sample came back because it was recovered" from "the sample was never
    /// lost" — which no single run can.
    ///
    /// Sample-driven only: neither `periodic_queries` nor `heartbeat` is armed,
    /// so a recovered sample is attributable to the gap that triggered the GET
    /// rather than to a timer or to a foreign publisher's beacon.
    pub(crate) advanced_recovery: bool,
    /// R311y444 — `--advanced-recovery-heartbeat`: additionally arm the HEARTBEAT
    /// retransmission trigger (`RecoveryConfig::with_heartbeat`), which declares
    /// a second subscriber on `<ke>/@adv/pub/**` and issues a recovery GET when a
    /// publisher's beacon reports samples past `last_delivered`.
    ///
    /// Requires `--advanced-recovery` (the trigger lives inside `RecoveryConfig`,
    /// so without recovery there is nothing to add it to); the parser rejects the
    /// pair rather than silently arming nothing.
    ///
    /// Kept separate from `--advanced-recovery` deliberately. The two triggers
    /// issue DIFFERENT selectors — sample-driven sends an OPEN `_sn=last+1..`
    /// while heartbeat sends a BOUNDED `_sn=last+1..hb` — and that difference is
    /// the only thing that distinguishes them on the wire when both could have
    /// fired, so a flag that armed both at once would make the distinction
    /// unobservable.
    pub(crate) advanced_recovery_heartbeat: bool,
    /// R311y447 — `--advanced-recovery-periodic <ms>`: additionally arm the
    /// PERIODIC retransmission trigger (`RecoveryConfig::with_periodic_queries`),
    /// a background loop that re-asks every known source `_sn=last+1..` on a
    /// cadence. `None` (default) leaves it unarmed.
    ///
    /// Requires `--advanced-recovery`, and kept separate from it for the same
    /// reason as the heartbeat twin: the three triggers must stay individually
    /// attributable.
    ///
    /// It carries a PERIOD rather than being a bare switch because the period is
    /// the observable. The periodic trigger emits the same OPEN `_sn=last+1..`
    /// selector the sample-driven one does, so selector shape cannot separate
    /// them — what separates them is that `periodic_requests`
    /// (`advanced_subscriber.rs:685-702`) asks on EVERY tick for every known
    /// source with no GET in flight, consulting nothing, while sample-driven
    /// needs a non-empty reorder buffer (`:605`). On a stream with no loss the
    /// two therefore differ in PRESENCE, not in shape — and a fixture asserting
    /// that needs to know the cadence to expect.
    ///
    /// R311y447-review — an earlier version of this doc said sample-driven fires
    /// "out of `handle_live`'s gap branch" and that `periodic_requests` mirrors
    /// zenoh's `PeriodicQuery::run`. Both were overstated: the sample-driven
    /// request is issued after the match on `!pending_samples.is_empty()`, which
    /// history buffering can also satisfy, and wz's periodic carries an in-flight
    /// gate upstream does not. See `periodic_requests`' own doc for the second.
    pub(crate) advanced_recovery_periodic_ms: Option<u64>,
    /// R311y445 — `--group-join <group>`'s bundle: join a zenoh-ext GROUP as a
    /// member and hold the session open so a foreign group peer sees this member
    /// in its view. `None` without the flag.
    ///
    /// A separate surface from the advanced-pubsub flags rather than an extension
    /// of them: the group plane is self-contained (its own bincode wire on its own
    /// keyexpr namespace, independent of `@adv`).
    pub(crate) group_join: Option<GroupJoinSpec>,
    /// R311y442 — `--advanced-publish <keyexpr>`'s bundle. The ANSWERING half of
    /// the advanced-pubsub plane: a wz `AdvancedPublisher` with a sample cache,
    /// which a FOREIGN advanced subscriber then drains. `None` without the flag.
    pub(crate) advanced_publish: Option<AdvancedPublishSpec>,
}

/// R311y442 — the `--advanced-publish` parameter bundle. A struct rather than
/// five more `Option` fields on [`DeclareEmitSpec`] for the reason the rest of
/// this module already settled: the task takes one spec, not a positional list.
///
/// The `advanced`-OFF build reports every field it is ignoring, one by one. That
/// is not a lint workaround: an operator who passed `--cache-max 8` to a binary
/// built without the feature needs to see that the depth was dropped too, not
/// just that the keyexpr was.
pub(crate) struct AdvancedPublishSpec {
    /// `--advanced-publish <keyexpr>` — the literal the burst publishes on, and
    /// the base of the `<keyexpr>/@adv/pub/<zid>/<eid>/_` cache KE derived from it.
    pub(crate) keyexpr: String,
    /// `--value <text>` — the burst payload, emitted as `[{idx:4}] {value}` to
    /// mirror upstream's own `z_advanced_pub` sample shape.
    pub(crate) value: String,
    /// `--advanced-publish-count <N>` — how many samples the burst emits.
    pub(crate) count: usize,
    /// `--cache-max <N>` — the publisher's cache depth (`CacheConfig::max_samples`).
    /// `None` keeps the wz default.
    pub(crate) cache_max: Option<usize>,
    /// Milliseconds between burst samples. Fixed rather than a flag: its only job
    /// is to keep the samples distinguishable in time for the `_time` filter, and
    /// a knob nothing varies is a knob that rots.
    pub(crate) interval_ms: u64,
    /// R311y444 — `--advanced-publish-heartbeat <ms>`: arm the publisher's
    /// last-sn heartbeat BEACON at this period
    /// (`MissDetectionConfig::heartbeat`). `None` (default) = no beacon, which
    /// is what makes the control twin of the beacon leg possible.
    ///
    /// This is the ANSWERING half's counterpart to `--advanced-recovery`: the
    /// beacon is what tells a subscriber that a sample it never saw exists at
    /// all. It matters most for the LAST sample of a burst, which no later live
    /// sample can reveal a gap before — so with the beacon off, a lost last
    /// sample is unrecoverable BY CONSTRUCTION rather than by timing.
    pub(crate) heartbeat_ms: Option<u64>,
}

/// R311y445 — the `--group-join` parameter bundle.
///
/// The `advanced`-OFF build reports every field it is ignoring, one by one, for
/// the same reason [`AdvancedPublishSpec`] does: an operator who passed a member
/// id needs to see that it was dropped too, not just that the group was.
pub(crate) struct GroupJoinSpec {
    /// `--group-join <group>` — the group name. Must be non-wild; `Group::join`
    /// rejects a wildcard and the demo surfaces that rejection rather than
    /// silently joining nothing.
    pub(crate) group: String,
    /// `--group-member-id <id>` — this member's id, which is the literal a
    /// foreign peer prints in its view listing, so a fixture greps for it.
    pub(crate) member_id: String,
    /// `--group-lease-secs <n>` — the member lease. A fixture matches it to the
    /// oracle's own `Duration::from_secs(3)` so both sides expire on one scale;
    /// wz's default (zenoh-ext's 18s) otherwise.
    pub(crate) lease_secs: Option<u64>,
}

/// R121k-5 — bool flag bundle for the three Remote* registry log
/// callbacks. Each `true` installs a callback that prints a
/// stderr line on the matching inbound Declare arm so an integration
/// test fixture can grep for the expected line shape.
pub(crate) struct RemoteLogSpec {
    pub(crate) on_remote_subscriber: bool,
    pub(crate) on_remote_queryable: bool,
    pub(crate) on_remote_liveliness: bool,
}

/// R121j-6-e2e — bool flag bundle for the initiator-side
/// ReplyRegistry log callbacks. Both flags require --query (the rid
/// the registry binds to is the rid of the outbound Query this demo
/// emits); the validation in `main` rejects mis-wired argv before
/// this struct is constructed. Each `true` installs a callback that
/// prints a stderr line on the matching inbound record so an
/// integration test fixture can grep for the expected line shape.
pub(crate) struct ReplyConsumerSpec {
    pub(crate) on_query_reply: bool,
    pub(crate) on_query_final: bool,
    /// R263 — the outbound Query's timeout (ms), handed to
    /// `QueryOptions::with_timeout_ms`. `Session::query` arms the
    /// pending entry's deadline from it when the Query is sent, and the
    /// R264 sweep_task surfaces on_final within that wall-clock budget
    /// when no Final arrives. `0` is the library default, as it is for
    /// every application query: a build with `query-timeout` resolves it
    /// to the 10 s default, one without has no deadline at all.
    pub(crate) query_timeout_ms: u32,
    /// R270 — sweep_task tick period (ms). Lower values tighten
    /// the bound on `on_final`'s post-deadline wall-time at the cost
    /// of more wake-ups. Must be > 0 (the main-side parser rejects
    /// 0 explicitly so this struct field can stay an unwrapped u32).
    /// The pre-R270 hardcoded value (100 ms) is the default the
    /// parser supplies when `--sweep-cadence-ms` is absent, so
    /// every existing wz-ap-demo invocation retains identical
    /// behaviour.
    pub(crate) sweep_cadence_ms: u32,
}

/// R121j-6-e2e — bundle of the Q/R role config. Carries the
/// queryable side (--queryable + --reply pair) and the z_get side
/// (--query) so a single demo can act as queryable, z_get, both, or
/// neither. Kept distinct from the publisher / subscriber / declare
/// configs because the wire-side dispatch tables (QueryableRegistry,
/// ReplyRegistry) live in a different module than the pubsub one.
/// R121j-5c-e2e-demo carried (--queryable, --reply, --query) on
/// separate run_demo parameters; R121j-6-e2e consolidates them so
/// run_demo's clippy::too_many_arguments threshold stays satisfied
/// with the new reply_log_spec.
pub(crate) struct QueryRoleSpec {
    pub(crate) queryable: Option<QueryableSpec>,
    pub(crate) query: Option<QueryEmitSpec>,
    /// liveliness-get — optional `--liveliness-get <keyexpr>` bundle.
    /// When `Some`, the demo spawns an Established-gated
    /// [`crate::tasks::liveliness_get_task`] that issues one
    /// [`wz::runtime_tokio::session::Session::liveliness_get`] snapshot
    /// query and logs each `LIVELINESS GET REPLY` + the terminating
    /// `LIVELINESS GET FINAL`. Grouped with the query role (both are
    /// reply-consuming "get" surfaces) though the wire is the
    /// declaration plane (a CURRENT liveliness Interest), not the
    /// Request/Query plane.
    pub(crate) liveliness_get: Option<LivelinessGetSpec>,
}

/// R311y481 — the `--queryable` bundle. Was a bare `(String, String)` tuple
/// (pattern, reply_text) threaded through [`QueryRoleSpec`]; `--reply-err` makes
/// the answer a two-armed CHOICE rather than a second string, so it is named per
/// the sibling idiom here ([`PublisherSpec`], [`DeclareEmitSpec`],
/// [`LivelinessGetSpec`]) instead of growing into a triple whose arms would be
/// distinguishable only by position.
pub(crate) struct QueryableSpec {
    /// `--queryable <keyexpr>` — the pattern the routed queryable declares on.
    pub(crate) keyexpr: String,
    /// How this queryable answers a matching inbound Query.
    pub(crate) reply: QueryableReply,
    /// R311y798 — `--queryable-complete`: declare this queryable COMPLETE, i.e.
    /// able to answer its whole keyexpr alone. Two consequences, and the flag
    /// exists for the second:
    ///
    /// 1. on the WIRE it sets the `QueryableInfo` ext's `C` bit, which is what
    ///    a peer reads to decide whether an `AllComplete` query may reach it;
    /// 2. LOCALLY it is the operand of the completeness conjunct in both the
    ///    dispatch filter and the matching-status verdict, so it is the only
    ///    thing that lets a session-local queryable satisfy an `AllComplete`
    ///    querier on the same session.
    ///
    /// Default `false`, which is zenoh's builder default and pico's
    /// `_Z_QUERYABLE_COMPLETE_DEFAULT` — so a run without the flag emits the
    /// same bytes it always did (pico omits the ext entirely at that value).
    pub(crate) complete: bool,
}

/// R311y481 — the queryable's answer form: an OK Put-form reply (`--reply`) or
/// an ERR reply (`--reply-err`).
///
/// An enum rather than two `Option<String>` fields because the two are mutually
/// exclusive on the wire — a queryable answers a given Query with one or the
/// other, never both — and the parser rejects the pair. Making the exclusion
/// unrepresentable is cheaper than a runtime guard
/// (`feedback_unrepresentable_over_test`).
pub(crate) enum QueryableReply {
    /// `--reply <text>` — a Put-form Reply carrying `text` as the payload. The
    /// R121j-5c-e2e shape, unchanged when `keyexprs` is empty: one reply under
    /// the query's own keyexpr.
    Ok {
        text: String,
        /// `--reply-keyexpr <keyexpr>`, repeatable: answer once per key, under
        /// that key, instead of once under the query's.
        ///
        /// It exists to put the `reply ⊆ query` contract on a wire a FOREIGN
        /// querier reads. A key outside the query is refused by wz's responder
        /// (`ReplyOut::send` of a keyed answer returns the refusal) unless the query
        /// carried `_anyke`, and the demo logs each key's verdict — which is
        /// what lets a zenoh `z_get` fixture tell "wz refused it" from "zenoh
        /// dropped it", since the latter leaves zenoh's own `didn't match
        /// query` warning behind. It lives on this arm alone because an
        /// ERR-form reply carries no keyexpr at all.
        keyexprs: Vec<String>,
    },
    /// `--reply-err <text>` — an ERR-form Reply carrying `text` as the error
    /// payload, via `wz_session_core::query_sink::ReplyOut::send_err`.
    ///
    /// `send_err` is signature-STABLE (ungated on the trait) but its emit is
    /// gated: `query.rs`'s impl stages it only under
    /// `#[cfg(feature = "query-reply-err")]` and drops the call otherwise. So an
    /// OFF build answers a matching Query with NOTHING — not with a degraded OK
    /// reply that would read like a working error path. That is what binds a
    /// foreign witness of this flag to the atom's OWN gated code
    /// (`feedback_claim_binds_to_atom_code`).
    Err(String),
}

/// R311y481 — the `--query` bundle. Was a bare `String` (the keyexpr) threaded
/// through `run_demo` and `spawn_background_tasks`; `--query-params` and
/// `--query-attachment` make it a three-field payload, so it is named per the
/// sibling idiom rather than grown into a tuple of two consecutive `Option`s.
///
/// Both new fields are feature-UNIFORM (always parsed), on the same terms as
/// `--namespace` / `--lowlatency` / `--publish-after-ms`: the argv surface must
/// parse identically in the OFF build. Their inertness is decided downstream by
/// `build_request_query_with_meta`, which threads `meta.parameters` only under
/// `#[cfg(feature = "query-selector-parameters")]` and `meta.attachment` only
/// under `#[cfg(feature = "query-attachment")]` — the atoms' own gates. A
/// build without them emits the same Query bytes as a run without the flags,
/// which is exactly the RED arm a damage test needs.
pub(crate) struct QueryEmitSpec {
    /// `--query <keyexpr>` — the literal the outbound Query carries.
    pub(crate) keyexpr: String,
    /// `--query-params <params>` — the URL-style selector parameters that ride
    /// the Query body's `Q_P` flag + params slice (what a zenoh selector spells
    /// after `?`). `None` elides the flag entirely.
    ///
    /// Foreign-observable with no patch: pico's stock queryable handlers print
    /// the keyexpr and the parameters CONCATENATED —
    /// `Received Query '<keyexpr><params>'` via `z_query_parameters`
    /// (`z_queryable.c:38-39`) — so a dropped `Q_P` slice prints the bare
    /// keyexpr and a witness on the full string separates the two.
    pub(crate) parameters: Option<String>,
    /// `--query-attachment <k>=<v>[,<k>=<v>…]` — kv pairs serialized into the
    /// Query attachment ext (0x05) in pico's `ze_serializer` sequence form.
    ///
    /// Pairs rather than an opaque blob because the ORACLE is structured: pico's
    /// `z_queryable_attachment` runs
    /// `ze_deserializer_deserialize_sequence_length` and prints one
    /// `i: <key>, <value>` line per pair, and a bare byte blob fails that
    /// deserialize and prints NOTHING (`z_queryable_attachment.c:71-87`). The
    /// same constraint the push-side `z_sub_attachment` witness lives under, so
    /// the same SSOT encodes it (`serialize_kv_attachment`).
    pub(crate) attachment: Option<Vec<(String, String)>>,
    /// `--query-after-ms <ms>` — hold the Query this long AFTER Established.
    ///
    /// The `--liveliness-get-after-ms` precedent, and needed for the SAME narrow
    /// reason that doc states: this Query is ONE-SHOT with no retry, so unlike the
    /// burst-driven publisher fixtures (whose 5x200ms burst covers the window for
    /// a remote declaration to land) it gets exactly one chance. A foreign
    /// queryable that has not finished declaring when the Query arrives never sees
    /// it, and the demo has nothing to absorb that with.
    ///
    /// This was MEASURED, not assumed: a hand run with no hold passed, and passed
    /// only because pico happened to print `Creating Queryable on` before the
    /// Query landed. Relying on that is the flake this knob removes — a fixture
    /// gates on pico's readiness line and sets the hold past it, so the ordering
    /// is owned rather than raced (`feedback_no_flaky_ever`,
    /// `feedback_hand_composed_fixture_needs_twin`).
    ///
    /// Deliberately NOT cfg-gated on any query atom, for the reason
    /// `--publish-after-ms` is not gated on `transport-keepalive`: it is a pure
    /// ordering delay, inert when the atoms are off, and it must stay reachable in
    /// the OFF build so the RED arm walks the identical path.
    pub(crate) after_ms: Option<u64>,
}

/// R311y353 — the `--liveliness-get` bundle. Was a bare `String` (the keyexpr)
/// threaded through `run_demo` and `spawn_background_tasks`; `--liveliness-get-
/// after-ms` makes it a two-field payload, so it is named per the sibling idiom
/// here ([`PublisherSpec`], [`DeclareEmitSpec`], [`QueryRoleSpec`],
/// [`RemoteLogSpec`], [`ReplyConsumerSpec`]) rather than grown into a tuple.
/// The atom's own surface has a further knob in reach for a later round
/// (`LivelinessGetOptions::timeout_ms`, which this task currently leaves at
/// `default()`), and a named struct is where that lands without touching a call
/// site.
pub(crate) struct LivelinessGetSpec {
    /// `--liveliness-get <keyexpr>` — the filter the CURRENT liveliness
    /// Interest carries.
    pub(crate) keyexpr: String,
    /// `--liveliness-get-after-ms <ms>` — hold the get this long AFTER
    /// Established.
    ///
    /// WHAT IT IS FOR, stated narrowly because R311y353 measured the wider claim
    /// and it was FALSE. The carried blocker for `liveliness-get` said the atom
    /// needed "an ordering the demo can't make" — wz asking before a foreign
    /// token holder had declared. That is NOT why the atom had no witness, and
    /// this knob is not what fixed it: a fixture can simply start the token
    /// holder first and gate on its declaration banner, and
    /// `wz_liveliness_get_zenohd_pico_interop.rs` passes with this hold set to
    /// nothing at all. The real blocker was zenoh-pico declining to answer any
    /// Interest on a unicast transport (`interest.c:533-535`), which no ordering
    /// could have touched.
    ///
    /// What survives is narrower and is a TIMING MARGIN, not a precondition: the
    /// get is ONE-SHOT and has no retry, so unlike the burst-driven tests here
    /// (whose 5x200ms burst is what "covers the window for the subscription to
    /// reach zenohd") it gets exactly one chance. The holder's banner proves it
    /// SENT its token, not that the router REGISTERED it. This hold covers that
    /// propagation window. It is a margin against a race not yet observed, kept
    /// because a one-shot proof has nothing else to absorb one — not evidence of
    /// a race that was.
    ///
    /// Deliberately NOT cfg-gated on `liveliness-get`, for the same reason
    /// `--publish-after-ms` is not gated on `transport-keepalive` and
    /// `--matching-log` is not gated on `session-matching`: it is a pure
    /// ordering delay, inert when the feature is off, and it must stay reachable
    /// in the OFF build. `Session::liveliness_get` is signature-stable and
    /// returns `LivelinessGetError::FeatureDisabled` when elided, so the OFF arm
    /// walks the identical path and logs no reply.
    pub(crate) after_ms: Option<u64>,
}

/// R2886 (open-debt item 824) — `--router` becomes `--router-hat` and nothing
/// else moves: a value that merely starts with the flag, and the flag's own
/// argument, pass through untouched.
#[cfg(all(test, feature = "routing-router"))]
mod canonical_run_flag_tests {
    use super::canonical_run_flags;

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn router_is_canonicalised_to_the_router_hat() {
        assert_eq!(
            canonical_run_flags(&argv(&["wz-ap-demo", "--router", "tcp/0.0.0.0:7447"])),
            argv(&["wz-ap-demo", "--router-hat", "tcp/0.0.0.0:7447"])
        );
    }

    #[test]
    fn only_the_exact_flag_moves() {
        let untouched = argv(&[
            "wz-ap-demo",
            "--router-hat",
            "tcp/a:1",
            "--router-link-weight",
            "0a=5",
            "--peer",
            "tcp/b:2",
        ]);
        assert_eq!(canonical_run_flags(&untouched), untouched);
    }
}

// R2158 (open-debt item 230) — the feature gate went with
// `parse_connect_retry`'s own: its consumer set now includes an ungated one, so
// these cases mean something on every build and no lane has to name a feature
// to select them.
#[cfg(test)]
mod link_config_flag_tests {
    use super::*;
    use wz::runtime_tokio::locator::{LinkSocketOptions, Proto};

    fn tuning(flags: &[&str]) -> Result<TransportTuning, String> {
        let mut args = vec!["--connect".to_string(), "tcp/127.0.0.1:7447".to_string()];
        args.extend(flags.iter().map(|f| f.to_string()));
        TransportTuning::from_argv(&args)
    }

    /// R2592 — each occurrence layers onto its kind, in argv order, and a kind
    /// never named keeps no defaults.
    #[test]
    fn link_config_layers_per_kind_in_argv_order() {
        let t = tuning(&[
            "--link-config",
            "tcp#so_rcvbuf=4096",
            "--link-config",
            "tls#so_sndbuf=8192",
            "--link-config",
            "tcp#so_sndbuf=16384;so_rcvbuf=2048",
        ])
        .expect("three valid spans");
        assert_eq!(
            t.link_defaults.for_proto(Proto::Tcp),
            &LinkSocketOptions {
                so_rcvbuf: Some(2048),
                so_sndbuf: Some(16384),
                ..LinkSocketOptions::NONE
            }
        );
        assert_eq!(t.link_defaults.for_proto(Proto::Tls).so_sndbuf, Some(8192));
        assert_eq!(
            tuning(&[]).unwrap().link_defaults,
            Default::default(),
            "no flag, no defaults"
        );
    }

    /// R2592 — a span this layer cannot carry is refused with the flag named,
    /// never dropped.
    #[test]
    fn a_link_config_the_layer_cannot_carry_is_refused() {
        for (value, needle) in [
            ("tcp", "expects <kind>#"),
            ("udp#so_rcvbuf=4096", "no per-link configuration for `udp`"),
            ("tcp#bind=127.0.0.1:0", "`bind` is not a key"),
            ("tls#so_rcvbuf=big", "--link-config 'tls#so_rcvbuf=big'"),
            ("unixpipe#so_rcvbuf=4096", "`so_rcvbuf` is not a key"),
            (
                "unixpipe#file_mask=0o660",
                "--link-config 'unixpipe#file_mask=0o660'",
            ),
        ] {
            let err = tuning(&["--link-config", value]).expect_err(value);
            assert!(err.contains(needle), "{value} -> {err}");
        }
    }

    /// The unixpipe kind carries `file_mask`, layered like the socket kinds: the
    /// last span that names it is the mode a silent locator gets.
    #[test]
    fn link_config_carries_the_unixpipe_file_mask() {
        let t = tuning(&[
            "--link-config",
            "unixpipe#file_mask=438",
            "--link-config",
            "unixpipe#file_mask=432",
        ])
        .expect("two valid spans");
        assert_eq!(t.link_defaults.unixpipe_file_mask(), Some(432));
        assert_eq!(
            tuning(&[]).unwrap().link_defaults.unixpipe_file_mask(),
            None
        );
    }

    /// Each certificate kind takes `close_link_on_expiration` on its own
    /// layer, and the flag on tcp is refused by name.
    #[test]
    fn link_config_carries_each_kinds_expiry_flag() {
        let t = tuning(&[
            "--link-config",
            "quic-datagram#close_link_on_expiration=true",
        ])
        .expect("a valid span");
        assert_eq!(
            t.link_defaults
                .close_link_on_expiration(Proto::QuicDatagram),
            Some(true)
        );
        assert_eq!(t.link_defaults.close_link_on_expiration(Proto::Quic), None);
        assert_eq!(t.link_defaults.close_link_on_expiration(Proto::Tls), None);
        let err = tuning(&["--link-config", "tcp#close_link_on_expiration=true"])
            .expect_err("tcp carries no expiry flag");
        assert!(
            err.contains("`close_link_on_expiration` is not a key"),
            "{err}"
        );
    }
}

/// Item 751 — `--gateway-south <partition>`: the flag hands its text to the
/// config reader's `gateway/south` reader, so what it takes and refuses is that
/// reader's (measured against zenohd's own loading in
/// `wz_south_partition_region_zenohd_interop`).
#[cfg(all(test, feature = "router-hat-router", feature = "zenoh-config"))]
mod gateway_south_flag_tests {
    use super::*;
    use wz::runtime_tokio::region_partition::SouthPartition;

    fn argv(value: Option<&str>) -> Vec<String> {
        let mut out = vec!["--router-hat".to_string(), "tcp/127.0.0.1:0".to_string()];
        if let Some(v) = value {
            out.push("--gateway-south".to_string());
            out.push(v.to_string());
        }
        out
    }

    /// Absent, and spelled `"auto"`, are the preset.
    #[test]
    fn absent_or_auto_is_the_preset() {
        assert_eq!(parse_gateway_south(&argv(None)), Ok(SouthPartition::Auto));
        assert_eq!(
            parse_gateway_south(&argv(Some(r#""auto""#))),
            Ok(SouthPartition::Auto)
        );
    }

    /// A list is a custom partition, one subregion per element, in order.
    #[test]
    fn a_list_is_a_custom_partition() {
        let parsed = parse_gateway_south(&argv(Some(
            r#"[ { filters: [ { zids: ["a1b2c3d4"] } ] }, { filters: [ { modes: ["peer"] } ] } ]"#,
        )))
        .expect("a valid partition");
        let SouthPartition::Custom(subregions) = parsed else {
            panic!("a list is not the preset: {parsed:?}");
        };
        assert_eq!(subregions.len(), 2);
    }

    /// What is not JSON5, and what the reader refuses, is refused with the flag
    /// named: a partition asked for and not applied places remotes nobody chose.
    #[test]
    fn a_value_the_reader_refuses_is_refused() {
        for bad in [
            "[ { filters: ",
            r#""manual""#,
            "[ { filters: [ { modes: 3 } ] } ]",
        ] {
            let err = parse_gateway_south(&argv(Some(bad))).expect_err(bad);
            assert!(err.starts_with("--gateway-south "), "{bad} -> {err}");
        }
    }
}

/// `--aggregation-subscribers` / `--aggregation-publishers`: absent is no
/// aggregate, a list is read in order where the build can apply it, and a list
/// that is not one of key expressions is refused with the flag named.
#[cfg(test)]
mod aggregation_flag_tests {
    use super::*;
    use wz::runtime_tokio::declaration_aggregation::DeclarationAggregation;

    fn argv(pairs: &[(&str, &str)]) -> Vec<String> {
        let mut out = vec!["--connect".to_string(), "tcp/127.0.0.1:7447".to_string()];
        for (flag, value) in pairs {
            out.push(flag.to_string());
            out.push(value.to_string());
        }
        out
    }

    #[test]
    fn absent_flags_aggregate_nothing() {
        assert_eq!(
            declaration_aggregation_flags(&argv(&[])),
            Ok(DeclarationAggregation::none())
        );
    }

    #[test]
    fn the_two_lists_reach_the_aggregation_the_build_can_hold() {
        let read = declaration_aggregation_flags(&argv(&[
            ("--aggregation-subscribers", r#"["demo/a/**", "demo/**"]"#),
            ("--aggregation-publishers", r#"["s/*/t"]"#),
        ]));
        let held = DeclarationAggregation::new(
            vec![String::from("demo/a/**"), String::from("demo/**")],
            vec![String::from("s/*/t")],
        );
        match held {
            Ok(held) => assert_eq!(read, Ok(held)),
            // A build without the inclusion test refuses the lists by the flags.
            Err(_) => assert!(read.unwrap_err().starts_with("--aggregation-subscribers")),
        }
    }

    #[test]
    fn a_list_that_is_not_one_of_key_expressions_is_refused_by_the_flag() {
        for (flag, bad) in [
            ("--aggregation-subscribers", r#""demo/**""#),
            ("--aggregation-subscribers", "[3]"),
            ("--aggregation-publishers", r#"["demo//x"]"#),
            ("--aggregation-publishers", "[ \"a\""),
        ] {
            let err = declaration_aggregation_flags(&argv(&[(flag, bad)])).expect_err(bad);
            assert!(err.contains(flag), "{bad} -> {err}");
        }
    }
}

/// `--stats-filters <list>`: absent is no filter, a list of key expressions is
/// the node's filters where the build counts stats and refused where it does
/// not, and a list of anything else is refused with the flag named.
#[cfg(test)]
mod stats_filters_flag_tests {
    use super::*;

    fn tuning(value: Option<&str>) -> Result<TransportTuning, String> {
        let mut argv = vec!["--listen".to_string(), "tcp/127.0.0.1:0".to_string()];
        if let Some(v) = value {
            argv.push("--stats-filters".to_string());
            argv.push(v.to_string());
        }
        TransportTuning::from_argv(&argv)
    }

    #[test]
    fn absent_names_no_key_and_a_list_is_read() {
        assert!(tuning(None).unwrap().stats_filters.is_empty());
        assert!(
            tuning(Some("[]")).unwrap().stats_filters.is_empty(),
            "an empty list asks for nothing, in every build"
        );
        let read = tuning(Some(r#"["home/**", "garden/*"]"#));
        if wz::runtime_tokio::node_stats::stats_compiled() {
            assert_eq!(read.unwrap().stats_filters.keys(), ["home/**", "garden/*"]);
        } else {
            assert!(read.unwrap_err().starts_with("--stats-filters"));
        }
    }

    #[test]
    fn a_list_that_is_not_one_of_key_expressions_is_refused() {
        for bad in [r#""home/**""#, "[3]", r#"["home//x"]"#, "[ \"a\""] {
            let err = tuning(Some(bad)).expect_err(bad);
            assert!(err.starts_with("--stats-filters "), "{bad} -> {err}");
        }
    }
}

/// R2633 — `--router-link-weight <zid>=<weight>`: what the flag takes, and what
/// it refuses because a stock zenohd refuses the equivalent document.
#[cfg(all(test, feature = "router-hat-router"))]
mod router_link_weight_flag_tests {
    use super::*;

    fn argv(specs: &[&str]) -> Vec<String> {
        let mut out = vec!["--router-hat".to_string(), "tcp/127.0.0.1:0".to_string()];
        for s in specs {
            out.push("--router-link-weight".to_string());
            out.push((*s).to_string());
        }
        out
    }

    /// Absent is not an error: a router with no weighted link is the shipped
    /// configuration, and every link then carries zenoh's default.
    #[test]
    fn an_absent_flag_yields_no_rows() {
        assert_eq!(parse_router_link_weights(&argv(&[])), Ok(Vec::new()));
    }

    /// REPEATABLE, in argv order, one destination each.
    #[test]
    fn each_occurrence_is_one_destination() {
        let rows = parse_router_link_weights(&argv(&["1=10", "b1b2c3d4=65535"]))
            .expect("two well-formed rows");
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].dst_zid,
            wz::runtime_tokio::routing_policy::Zid::from_slice(&[0x01])
        );
        assert_eq!(rows[0].weight.get(), 10);
        assert_eq!(rows[1].weight.get(), 65535);
    }

    /// The refusals, each one a stock zenohd makes on the config that says the
    /// same thing (measured against the pinned binary, R2633). A DUPLICATE is
    /// deliberately absent from this list: it parses here and is refused by
    /// `link_weights_from_config`, which is where the config file's duplicate is
    /// refused too — one rule for both entry points.
    #[test]
    fn a_spelling_a_conforming_node_refuses_is_refused_here() {
        for spec in [
            "1",       // no `=`
            "=10",     // no zid
            "1=",      // no weight
            "ABC=10",  // uppercase zid
            "01=10",   // leading-zero zid
            "1=0",     // zero weight
            "1=65536", // past u16
            "1=-1",    // negative
            "1=ten",   // not a number
        ] {
            assert!(
                parse_router_link_weights(&argv(&[spec])).is_err(),
                "{spec} was accepted"
            );
        }
        // A duplicate destination PARSES — the refusal is the map build's.
        let rows = parse_router_link_weights(&argv(&["1=10", "1=20"]))
            .expect("a duplicate parses at the flag");
        assert_eq!(rows.len(), 2);
        assert!(wz::runtime_tokio::routing_policy::link_weights_from_config(&rows).is_err());
    }
}

#[cfg(test)]
mod start_window_tests {
    use super::*;
    use std::time::Duration;

    fn window(flags: &[&str]) -> Result<Option<Duration>, String> {
        let args: Vec<String> = ["--peer", "tcp/127.0.0.1:0"]
            .iter()
            .chain(flags)
            .map(|word| (*word).to_owned())
            .collect();
        parse_start_window(&args)
    }

    /// A peer waits for its dials for upstream's 500 ms, or for the delay it is told, and one told
    /// `connect_scouted` false waits for nobody whatever the delay.
    #[test]
    fn a_window_is_the_delay_unless_the_peer_waits_for_nobody() {
        for (flags, expected) in [
            (&[][..], Some(Duration::from_millis(500))),
            (
                &["--connect-scouted", "true"],
                Some(Duration::from_millis(500)),
            ),
            (&["--scouting-delay", "40"], Some(Duration::from_millis(40))),
            (&["--scouting-delay", "0"], Some(Duration::ZERO)),
            (&["--connect-scouted", "false"], None),
            (
                &["--scouting-delay", "40", "--connect-scouted", "false"],
                None,
            ),
        ] {
            assert_eq!(window(flags), Ok(expected), "{flags:?}");
        }
    }

    /// A value neither flag takes is refused by its flag and never read as the default.
    #[test]
    fn a_malformed_value_is_refused_by_its_flag() {
        for (flag, value) in [
            ("--scouting-delay", "soon"),
            ("--scouting-delay", "-1"),
            ("--scouting-delay", ""),
            ("--connect-scouted", "yes"),
            ("--connect-scouted", ""),
        ] {
            let refused = window(&[flag, value]).expect_err("no such value");
            assert!(
                refused.starts_with(&format!("{flag}: `{value}` is ")),
                "{refused}"
            );
        }
    }
}

#[cfg(test)]
mod connect_retry_tests {
    use super::*;

    fn argv(spec: &str) -> Vec<String> {
        vec![
            "--router-hat".to_string(),
            "tcp/127.0.0.1:0".to_string(),
            "--connect-retry".to_string(),
            spec.to_string(),
        ]
    }

    /// The flag is OPTIONAL and its absence is not an error — the caller keeps
    /// zenoh's own default. Pinned so a future round cannot make the schedule
    /// mandatory without noticing that every existing invocation omits it.
    #[test]
    fn an_absent_flag_yields_none_not_an_error() {
        let args = vec!["--router-hat".to_string(), "tcp/127.0.0.1:0".to_string()];
        assert_eq!(parse_connect_retry(&args), Ok(None));
    }

    /// The accepted spelling, and it must reach all THREE fields unswapped —
    /// deliberately three distinct values, so a transposition cannot pass.
    #[test]
    fn a_triple_parses_into_all_three_fields() {
        let policy = parse_connect_retry(&argv("40,320,3")).unwrap().unwrap();
        assert_eq!(policy.period_init_ms, 40);
        assert_eq!(policy.period_max_ms, 320);
        assert_eq!(policy.period_increase_factor, 3.0);
        // And the parsed policy actually schedules: 40 -> 120 -> 320 (clamped).
        let mut period = policy.period();
        assert_eq!(
            (0..4).map(|_| period.next_ms()).collect::<Vec<_>>(),
            vec![40, 120, 320, 320]
        );
    }

    /// `factor 1` is the CONSTANT schedule — the pre-y786 behaviour, still
    /// reachable, because a deploy that wants a flat cadence must be able to say
    /// so rather than having it removed by the round that added growth.
    #[test]
    fn a_factor_of_one_is_accepted_as_the_constant_schedule() {
        let policy = parse_connect_retry(&argv("250,0,1")).unwrap().unwrap();
        assert!(!policy.grows());
        let mut period = policy.period();
        assert_eq!(
            (0..3).map(|_| period.next_ms()).collect::<Vec<_>>(),
            vec![250, 250, 250]
        );
    }

    /// Every REJECTED spelling, as a set. A malformed schedule must not degrade
    /// to the default: the node would run, dial, and reconnect on a cadence the
    /// operator did not ask for, with nothing in the logs contradicting it.
    #[test]
    fn malformed_schedules_are_refused_not_defaulted() {
        for spec in [
            "",              // empty
            "1000",          // one field
            "1000,4000",     // two fields
            "1000,4000,2,5", // four fields
            "abc,4000,2",    // init not a number
            "1000,xyz,2",    // max not a number
            "1000,4000,x",   // factor not a number
            "-1,4000,2",     // negative init (u64)
            "1000,4000,0.5", // shrinking factor
            "1000,4000,0",   // zero factor
            "1000,4000,nan", // non-finite factor
            "4000,1000,2",   // ceiling below the opening wait
        ] {
            let got = parse_connect_retry(&argv(spec));
            assert!(got.is_err(), "`{spec}` must be refused, got {got:?}");
        }
    }

    /// `max = 0` is zenoh's NO-CEILING sentinel, so it must survive the
    /// below-init check that rejects `4000,1000,2` — the one case where a
    /// smaller max is legal.
    #[test]
    fn a_zero_ceiling_is_not_read_as_below_init() {
        let policy = parse_connect_retry(&argv("1000,0,2")).unwrap().unwrap();
        assert_eq!(policy.period_max_ms, 0);
        let mut period = policy.period();
        assert_eq!(
            (0..3).map(|_| period.next_ms()).collect::<Vec<_>>(),
            vec![1000, 2000, 4000],
            "0 must mean unbounded here too, not an immediate clamp"
        );
    }
}

// R2436 (§5.24 `storage-mgr-dynamic-volume-loading`) — the accept/reject set of
// `bind_volume_configs`, which IS the N-volume pairing syntax the atom's residual
// said was missing. Gated exactly as the function is, so no lane has to name a
// feature these cases do not select.
#[cfg(all(unix, feature = "storage-mgr-dynamic-volume-loading"))]
#[cfg(test)]
mod volume_config_binding_tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn cfgs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The SHIPPED pre-R2436 spelling, byte-identical: one volume, one bare
    /// config, bound verbatim. Layer E14's four legs and every operator script
    /// pass exactly this, so it is pinned FIRST — a pairing syntax that broke the
    /// singular case would have moved the residual rather than discharged it.
    #[test]
    fn one_volume_takes_a_bare_config_verbatim() {
        assert_eq!(
            bind_volume_configs(&ids(&["wzvol_example"]), &cfgs(&["/tmp/root"])),
            Ok(vec![Some("/tmp/root".to_string())])
        );
    }

    /// A volume needs no config, and absence is not an error — `configure(None)`
    /// is what the trait takes and what the bundled example volume accepts.
    #[test]
    fn a_volume_with_no_config_binds_none() {
        assert_eq!(
            bind_volume_configs(&ids(&["a", "b"]), &[]),
            Ok(vec![None, None])
        );
    }

    /// THE atom: N volumes, each config bound BY THE VOLUME'S DECLARED ID, and
    /// the binding is independent of argv order — which is the whole point.
    /// `b`'s config is written FIRST and still lands on `b`, so an operator who
    /// reorders the flags gets the same volume set. An ordinal pairing passes the
    /// in-order case and fails this one.
    #[test]
    fn n_volumes_bind_by_name_not_by_argv_order() {
        assert_eq!(
            bind_volume_configs(&ids(&["a", "b"]), &cfgs(&["b=/second", "a=/first"])),
            Ok(vec![
                Some("/first".to_string()),
                Some("/second".to_string())
            ])
        );
    }

    /// Only the FIRST `=` separates; the config keeps every later one verbatim.
    /// A volume's config text is the volume's own language and may be `k=v`
    /// pairs, which is what upstream's per-volume `rest` map holds.
    #[test]
    fn only_the_first_equals_separates() {
        assert_eq!(
            bind_volume_configs(&ids(&["a"]), &cfgs(&["a=k1=v1,k2=v2"])),
            Ok(vec![Some("k1=v1,k2=v2".to_string())])
        );
    }

    /// A bare config with N volumes loaded is REFUSED, not guessed. This is the
    /// sentence the residual named: "pairing an i-th config to an i-th path by
    /// argv order is an interface that misfires silently". Here it does not
    /// misfire and it is not silent.
    #[test]
    fn a_bare_config_with_two_volumes_is_refused_naming_them() {
        let err = bind_volume_configs(&ids(&["a", "b"]), &cfgs(&["/tmp/root"]))
            .expect_err("ambiguous, must not bind");
        assert!(err.contains("does not name a volume"), "{err}");
        assert!(err.contains("'a'") && err.contains("'b'"), "{err}");
        assert!(err.contains("<volume_id>=<config>"), "{err}");
    }

    /// An id-shaped key naming a volume that is not loaded is REFUSED rather than
    /// read as a directory literally called `influx=/data`. With ONE volume
    /// loaded this is the case that would otherwise fall through to the bare arm,
    /// so it is the sharpest of the set.
    #[test]
    fn a_config_naming_an_unloaded_volume_is_refused_even_with_one_loaded() {
        let err = bind_volume_configs(&ids(&["wzvol_example"]), &cfgs(&["influx=/data"]))
            .expect_err("names a volume that does not exist");
        assert!(err.contains("names volume 'influx'"), "{err}");
        assert!(err.contains("'wzvol_example'"), "{err}");
    }

    /// A bare config that CONTAINS `=` is still a config: its prefix is not
    /// id-shaped (a `/` disqualifies it), so it binds verbatim. The pairing
    /// syntax must not capture a path an operator already ships.
    #[test]
    fn a_path_shaped_value_containing_equals_stays_bare() {
        assert_eq!(
            bind_volume_configs(&ids(&["a"]), &cfgs(&["/tmp/a=b"])),
            Ok(vec![Some("/tmp/a=b".to_string())])
        );
        // The documented escape for the one ambiguous shape: a bare RELATIVE name
        // containing `=`, whose prefix would otherwise look like an id.
        assert_eq!(
            bind_volume_configs(&ids(&["a"]), &cfgs(&["./x=b"])),
            Ok(vec![Some("./x=b".to_string())])
        );
    }

    /// Two configs for one volume is REFUSED rather than last-wins. Silent
    /// last-wins is how a volume comes up on the root the operator typed FIRST
    /// and then corrected, or the other way round, with nothing in the log.
    #[test]
    fn two_configs_for_one_volume_are_refused() {
        let err = bind_volume_configs(&ids(&["a", "b"]), &cfgs(&["a=/one", "a=/two"]))
            .expect_err("one volume takes one config");
        assert!(err.contains("twice for volume 'a'"), "{err}");
    }

    /// The singular case's duplicate arm: the bare spelling is not a way around
    /// the rule above.
    #[test]
    fn two_bare_configs_for_one_volume_are_refused() {
        let err = bind_volume_configs(&ids(&["a"]), &cfgs(&["/one", "/two"]))
            .expect_err("one volume takes one config");
        assert!(err.contains("twice for volume 'a'"), "{err}");
    }

    /// The id-shape predicate's own boundary, pinned separately because both
    /// directions are load-bearing: it decides whether a value is a KEY or a
    /// CONFIG, and each mistake is one of the two misfires this round removed.
    #[test]
    fn the_id_shape_predicate_separates_ids_from_paths() {
        for id in ["wzvol_example", "fs", "a-b", "v2", "A_1"] {
            assert!(looks_like_volume_id(id), "{id} is id-shaped");
        }
        for path in ["", "/tmp/x", "./x", "a.b", "a b", "a/b", "a:b"] {
            assert!(!looks_like_volume_id(path), "{path:?} is not id-shaped");
        }
    }
}

// Last in the file on purpose: `flag_precondition_gate.py` reads the file down to its FIRST
// `#[cfg(test)]` to find the emission sites, so a test module above them reads as no sites.
#[cfg(all(test, feature = "router-hat-router"))]
mod capacity_flag_tests {
    use super::parse_capacity_contract;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_string()).collect()
    }

    #[test]
    fn no_flag_declares_nothing() {
        assert_eq!(parse_capacity_contract(&words(&["--router-hat"])), Ok(None));
    }

    #[test]
    fn a_percent_of_a_core_is_parts_per_million() {
        let contract = parse_capacity_contract(&words(&["--cpu-share", "1.3"]))
            .unwrap()
            .unwrap();
        assert_eq!(contract.share_ppm(), 13_000);
        assert_eq!(contract.data_wait_ms(), None);
        let more = parse_capacity_contract(&words(&["--cpu-share", "250"]))
            .unwrap()
            .unwrap();
        assert_eq!(more.share_ppm(), 2_500_000, "more than one core is a share");
    }

    #[test]
    fn a_data_wait_rides_a_share() {
        let contract =
            parse_capacity_contract(&words(&["--cpu-share", "5", "--max-data-wait", "2000"]))
                .unwrap()
                .unwrap();
        assert_eq!(contract.data_wait_ms(), Some(2_000));
    }

    #[test]
    fn a_declaration_that_cannot_be_a_promise_is_an_error() {
        for bad in [
            words(&["--cpu-share", "0"]),
            words(&["--cpu-share", "-1"]),
            words(&["--cpu-share", "many"]),
            words(&["--cpu-share", "nan"]),
            words(&["--cpu-share", "1e12"]),
            words(&["--cpu-share", "5", "--max-data-wait", "0"]),
            words(&["--cpu-share", "5", "--max-data-wait", "soon"]),
            words(&["--max-data-wait", "2000"]),
        ] {
            assert!(
                parse_capacity_contract(&bad).is_err(),
                "{bad:?} is not a promise a router can keep"
            );
        }
    }
}

#[cfg(all(test, any(feature = "routing-peer", feature = "router-hat-router")))]
mod accept_bound_flag_tests {
    use super::parse_accept_bounds;
    use wz::runtime_tokio::accept_bounds::AcceptBounds;

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_string()).collect()
    }

    #[test]
    fn absent_flags_leave_upstreams_own_bounds() {
        assert_eq!(parse_accept_bounds(&words(&[])), AcceptBounds::default());
    }

    #[test]
    fn each_flag_sets_its_own_bound_and_leaves_the_other() {
        let both = parse_accept_bounds(&words(&[
            "--accept-pending",
            "4096",
            "--accept-timeout-ms",
            "250",
        ]));
        assert_eq!((both.pending, both.timeout_ms), (4096, 250));
        let only_pending = parse_accept_bounds(&words(&["--accept-pending", "7"]));
        assert_eq!(only_pending.pending, 7);
        assert_eq!(only_pending.timeout_ms, AcceptBounds::default().timeout_ms);
    }

    #[test]
    fn a_zero_or_malformed_value_keeps_the_default() {
        for bad in [
            ["--accept-pending", "0"],
            ["--accept-pending", "many"],
            ["--accept-timeout-ms", "0"],
            ["--accept-timeout-ms", "soon"],
        ] {
            assert_eq!(
                parse_accept_bounds(&words(&bad)),
                AcceptBounds::default(),
                "{bad:?}"
            );
        }
    }
}

/// §5.23 `adminspace-core` — what a single-session run makes of
/// `--config-queryable` and the flags that qualify it.
#[cfg(test)]
mod session_admin_tests {
    use super::{session_admin_spec, single_session_admin_refusal, SessionAdminSpec};

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// Without `--config-queryable` nothing is hosted, and the permits are
    /// inert as they are on a `--peer` that hosts nothing, in every build.
    #[test]
    fn without_config_queryable_nothing_is_hosted() {
        for args in [
            argv(&["--connect", "tcp/r:7447"]),
            argv(&[
                "--connect",
                "tcp/r:7447",
                "--no-admin-read",
                "--config-write-permit",
            ]),
        ] {
            assert_eq!(
                session_admin_spec(&args, "--connect", None, false),
                Ok(None)
            );
        }
    }

    /// A client (dialled or scouted) hosts its admin space where the build
    /// compiles the host, with the permits the flags state, and is refused by
    /// the feature's name where it does not.
    #[test]
    fn a_client_hosts_its_admin_space_where_the_build_compiles_one() {
        let metadata = wz::runtime_tokio::json5::parse("{ name: 'client-a' }").expect("JSON5");
        for flag in ["--connect", "--scout"] {
            let args = argv(&[
                flag,
                "--config-queryable",
                "--no-admin-read",
                "--config-write-permit",
            ]);
            let got = session_admin_spec(&args, flag, Some(metadata.clone()), false);
            if cfg!(feature = "adminspace-core") {
                assert_eq!(
                    got,
                    Ok(Some(SessionAdminSpec {
                        read: false,
                        write: true,
                        metadata: Some(metadata.clone()),
                    })),
                    "{flag}"
                );
            } else {
                let refused = got.expect_err("no host in this build");
                assert!(refused.contains("adminspace-core"), "{flag}: {refused}");
            }
        }
    }

    /// The defaults are upstream's `PermissionsConf`: read granted, write not.
    #[cfg(feature = "adminspace-core")]
    #[test]
    fn the_permits_default_to_upstreams() {
        let args = argv(&["--connect", "tcp/r:7447", "--config-queryable"]);
        assert_eq!(
            session_admin_spec(&args, "--connect", None, false),
            Ok(Some(SessionAdminSpec {
                read: true,
                write: false,
                metadata: None,
            }))
        );
    }

    /// The one-shot acceptor is refused in every build, and the refusal names
    /// the run-mode that does host a peer's admin space.
    #[test]
    fn the_one_shot_acceptor_hosts_none() {
        let args = argv(&["--listen", "tcp/127.0.0.1:0", "--config-queryable"]);
        let refused = session_admin_spec(&args, "--listen", None, false).expect_err("refused");
        assert!(refused.contains("--peer"), "{refused}");
    }

    /// On the cooperative engine every single-session run hosts its admin space,
    /// the listener's too, in every build: the zenoh crate's session declares it.
    /// Turned red by a refusal that does not read the engine.
    #[test]
    fn on_the_cooperative_engine_every_single_session_run_hosts() {
        for flag in ["--listen", "--connect", "--scout"] {
            assert_eq!(single_session_admin_refusal(flag, true), None, "{flag}");
            let args = argv(&[
                flag,
                "tcp/127.0.0.1:0",
                "--config-queryable",
                "--config-write-permit",
            ]);
            assert_eq!(
                session_admin_spec(&args, flag, None, true),
                Ok(Some(SessionAdminSpec {
                    read: true,
                    write: true,
                    metadata: None,
                })),
                "{flag}"
            );
        }
    }

    /// The mesh run-modes host their admin space in their own arms, so this
    /// refusal has nothing to say about them.
    #[test]
    fn the_mesh_run_modes_are_not_refused_here() {
        for flag in ["--peer", "--router-hat", "--storage-host"] {
            assert_eq!(single_session_admin_refusal(flag, false), None, "{flag}");
        }
    }
}

// Below the emission sites, as every test module of this file is (see `capacity_flag_tests`).
#[cfg(all(test, feature = "router-hat-router"))]
mod multicast_max_sessions_flag_tests {
    use super::parse_multicast_max_sessions;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    /// Absent is no cap; any count is read, zero included; anything else is refused by the
    /// flag's name rather than replaced by a default.
    #[test]
    fn the_flag_reads_a_count_zero_included_and_refuses_anything_else() {
        assert_eq!(parse_multicast_max_sessions(&argv(&[])), Ok(None));
        let flag = "--multicast-max-sessions";
        assert_eq!(
            parse_multicast_max_sessions(&argv(&[flag, "1000"])),
            Ok(Some(1000))
        );
        assert_eq!(
            parse_multicast_max_sessions(&argv(&[flag, "0"])),
            Ok(Some(0))
        );
        for bad in ["-1", "ten", "1.5", ""] {
            let err = parse_multicast_max_sessions(&argv(&[flag, bad]))
                .expect_err("a value that is not a count is refused");
            assert!(
                err.contains("--multicast-max-sessions expects"),
                "{bad}: {err}"
            );
        }
    }
}

/// The tuning a node runs with is read under the snapshot `main` hands it, not under the demo's
/// own: the snapshot is what every session the node opens is given.
#[cfg(test)]
mod transport_tuning_policy_tests {
    use super::*;
    use wz::runtime_tokio::policy::SessionPolicy;
    use wz::runtime_tokio::policy_document::{resolve, Layer, Origin, Stated, Statement};

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    /// The build defaults with `sn-resolution` at another width the build's domain allows; the
    /// build defaults themselves where it allows one width.
    fn a_chosen_snapshot() -> SessionPolicy {
        let defaults = SessionPolicy::defaults();
        ["bits-8", "bits-16", "bits-32", "bits-64"]
            .into_iter()
            .filter_map(|width| {
                let statements = [Statement::new("sn-resolution", width)];
                let layer = Layer {
                    origin: Origin::Document,
                    statements: Stated::Read(&statements),
                };
                resolve(defaults, &[layer]).ok()
            })
            .map(|resolved| resolved.policy)
            .find(|policy| *policy != defaults)
            .unwrap_or(defaults)
    }

    #[test]
    fn the_tuning_carries_the_snapshot_it_is_read_under() {
        let chosen = a_chosen_snapshot();
        let build = wz::runtime_tokio::limits::SessionLimits::BUILD;
        let tuning =
            TransportTuning::from_argv_under(&argv(&["--lease-ms", "2000"]), chosen, &build)
                .expect("the flags read");
        assert_eq!(tuning.policy, chosen);
        // The width a node offers when no flag states one is the snapshot's.
        assert_eq!(tuning.sn_resolution, chosen.sn_resolution());
        assert_eq!(tuning.lease_ms, 2000);
        // A flag still states over the snapshot's default.
        let stated =
            TransportTuning::from_argv_under(&argv(&["--sn-resolution", "16bit"]), chosen, &build)
                .expect("the flags read");
        assert_eq!(
            stated.sn_resolution,
            wz::runtime_tokio::policy::SnResolution::Bits16
        );
        assert_eq!(stated.policy, chosen);
    }

    /// The window the snapshot's `tx-no-progress-deadline` gives the queue is held against the
    /// total wait the flags state: a total shorter than the window is refused and names its
    /// flag, and one as long as the window is read. A build whose domain cannot select the
    /// policy on gives no window, and has nothing to hold the wait against.
    #[test]
    fn a_total_wait_shorter_than_the_no_progress_window_is_refused() {
        use wz::runtime_tokio::policy::TxNoProgressDeadline;
        let mut on = SessionPolicy::defaults();
        if on
            .select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .is_err()
        {
            return;
        }
        let build = wz::runtime_tokio::limits::SessionLimits::BUILD;
        let window = TransportTuning::of_snapshot(on, &build)
            .tx_queue
            .no_progress_us
            .expect("the policy on gives the queue its window");
        let at = |total_us: u64| {
            let total_us = total_us.to_string();
            TransportTuning::from_argv_under(
                &argv(&["--wait-before-close-us", total_us.as_str()]),
                on,
                &build,
            )
        };
        let err = at(window - 1).expect_err("a total wait shorter than the window");
        assert!(err.contains("--wait-before-close-us"), "{err}");
        assert_eq!(
            at(window)
                .expect("a total wait as long as the window")
                .tx_queue
                .wait_before_close_us,
            window
        );
    }

    /// `TX_NO_PROGRESS_WINDOW_US` stated in the node's limits is the window the total wait the
    /// flags state is held against: a total a microsecond shorter than the stated window is
    /// refused, one as long is read, whatever the build's window is.
    #[test]
    fn tx_no_progress_window_us_stated_is_the_window_the_flags_are_held_to() {
        use wz::runtime_tokio::policy::TxNoProgressDeadline;
        let mut on = SessionPolicy::defaults();
        if on
            .select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .is_err()
        {
            return;
        }
        let mut limits = wz::runtime_tokio::limits::SessionLimits::BUILD;
        if limits.select_tx_no_progress_window_us(2_000).is_err() {
            // A build of one value refuses another: there is no other snapshot to hand.
            return;
        }
        let at = |total_us: u64| {
            let total_us = total_us.to_string();
            TransportTuning::from_argv_under(
                &argv(&["--wait-before-close-us", total_us.as_str()]),
                on,
                &limits,
            )
        };
        let err = at(1_999).expect_err("a total wait shorter than the stated window");
        assert!(err.contains("2000 us"), "{err}");
        let read = at(2_000).expect("a total wait as long as the stated window");
        assert_eq!(read.tx_queue.no_progress_us, Some(2_000));
    }
}

#[cfg(all(test, feature = "transport-multilink"))]
mod max_links_tests {
    use super::parse_max_links;
    use wz::runtime_tokio::face_links::{admit_max_links, LinksPastFace};

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// One link with no flag or a malformed one, the stated count within the face, and a count
    /// one past the links a face of the build holds refused with the open plan's judgement. Red
    /// when the flag is read past the face, or a malformed value stops falling back to one.
    #[test]
    fn max_links_past_the_links_a_face_holds_is_refused() {
        assert_eq!(parse_max_links(&argv(&[])), Ok(1));
        assert_eq!(parse_max_links(&argv(&["--max-links", "x"])), Ok(1));
        assert_eq!(parse_max_links(&argv(&["--max-links", "0"])), Ok(1));
        let held = match admit_max_links(usize::MAX) {
            Err(LinksPastFace { held, .. }) => held,
            Ok(_) => unreachable!("no face holds usize::MAX links"),
        };
        let at = held.to_string();
        assert_eq!(parse_max_links(&argv(&["--max-links", &at])), Ok(held));
        let past = (held + 1).to_string();
        assert_eq!(
            parse_max_links(&argv(&["--max-links", &past])),
            Err(LinksPastFace {
                stated: held + 1,
                held
            })
        );
    }
}

/// The snapshot a demo node no file describes opens under keeps zenoh's own values.
#[cfg(test)]
mod opening_policy_tests {
    use super::resolve_policy;
    use wz::runtime_tokio::policy::{original_default, Original, POLICIES};

    /// A demo node no file describes opens at zenoh's own value of each policy whose declared
    /// default moved to zenoh-pico's own, so what the demo runs did not move with the core's
    /// defaults. A value is read where the build's domain holds it, which an environment that
    /// states the policy narrows to the stated value. Turned red by an open resolved over the
    /// declared default rather than zenoh's, or by a table that lost zenoh's own value of one.
    #[test]
    fn a_node_opens_at_zenohs_own_values_not_the_declared_defaults() {
        const MOVED: [(&str, &str); 29] = [
            ("tx-expiry-keeps-session", "off"),
            ("multicast-link-requires-iface", "off"),
            ("crossing-links", "tie-by-zid"),
            ("handshake-cookie", "stateless"),
            ("held-publish-drop", "held-faces"),
            ("aggregate-filter-match", "intersects"),
            ("lookup-after-loss", "off"),
            ("tls-empty-roots-refused", "off"),
            ("declare-qos-ext", "stamped"),
            ("held-replies-at-deadline", "deliver"),
            ("redeclared-key-announce", "once"),
            ("initial-push-interest-id", "none"),
            ("reply-err-key", "query-key"),
            ("reply-err-qos", "query"),
            ("unwritable-reply", "answer-err"),
            ("join-sn-resolution", "default"),
            ("open-initial-sn", "zid-hash"),
            ("link-lease", "peers"),
            ("droppable", "best-effort-or-drop"),
            ("initial-push-remote", "north-bound-peer"),
            ("fragment-first-after-gap", "restart"),
            ("stale-sn-chain", "keep"),
            ("reply-ext-chain", "read-past"),
            ("retraction-naming", "none"),
            ("entity-key-declaration", "zenoh"),
            ("link-refusal", "close-with-reason"),
            ("establishment-failure", "close-with-reason"),
            ("lease-expiry", "after-last-receipt"),
            ("endpoint-pair-rule", "zenoh"),
        ];
        let opened = resolve_policy();
        for (id, own) in MOVED {
            assert_eq!(original_default(id, Original::Zenoh), Some(own), "{id}");
            let Some(entry) = POLICIES.iter().find(|entry| entry.is_named(id)) else {
                // The one of them a capability carries has no row in a build without it, which
                // runs its first value alone, `off`, zenoh's own.
                assert_eq!(id, "tls-empty-roots-refused");
                assert!(!opened.tls_empty_roots_refused());
                continue;
            };
            if entry.domain().contains(own) {
                assert_eq!(entry.value_in(&opened), own, "{id}");
            }
        }
    }
}
