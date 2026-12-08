// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// wz-ap-demo — CLI banner + `--help` text.
//
// R285 — extracted from `main.rs` as part of Phase 1 module
// decomposition (the R281 carry). Pure code-move, no behaviour
// change. The `ABOUT` constant doubles as the banner emitted ahead
// of role logging in `main`, and as the header line of the
// `--help` block; keeping both in one module keeps the version
// string single-sourced from `CARGO_PKG_VERSION`.

pub(crate) const ABOUT: &str = concat!(
    "wz-ap-demo ",
    env!("CARGO_PKG_VERSION"),
    " — AP MVP demo binary",
);

/// R311y482 — the compiled feature set, as ONE line on stderr, emitted by every
/// invocation before any mode branches.
///
/// WHY THIS EXISTS, and it is not convenience. Every feature-set-specific lane
/// writes the SAME artifact path (`crates/target/debug/wz-ap-demo`), so whichever
/// `cargo build` ran last wins, and a fixture that needs a different set silently
/// drives the wrong binary. That cost THREE misdiagnoses in one session: a
/// `preset-ap-full` reply-err leg read as a wz defect against an ap-client build;
/// `wz_advanced_pubsub_zenoh_ext_interop` reported 11 failures against an ap-full
/// build (which deliberately excludes `advanced`); and a damage test read GREEN.
/// In every case the captured stderr already existed and simply did not say which
/// binary had produced it.
///
/// Each entry is the demo's OWN cargo key, so this reports what argv can reach —
/// not what the wz library was compiled with. A key absent from the list is a
/// flag that will be rejected or run INERT, which is exactly the question a
/// failing fixture needs answered. Deliberately a flat sorted list rather than a
/// hash: a fixture asserts `contains("advanced")`, and a hash would force every
/// reader to look up what it meant.
///
/// R311y489 — the list is GENERATED (`build.rs`), not hand-maintained. It was a
/// `push_if!` enumeration until this round measured it against the manifest and
/// found four declared features it never mentioned — `adminspace-read`,
/// `routing-router-hat`, `storage-backend-filesystem`, and the `preset-*` keys
/// that name which binary this is at all. Given the promise the paragraph above
/// makes, an omission does not read as silence; it reads as "that flag is off".
/// The generator derives the key set from `[features]` and the on/off answer from
/// cargo's own `CARGO_FEATURE_*`, and fails the build on any enabled feature it
/// could not account for — so the two can no longer disagree.
pub(crate) fn build_features() -> String {
    format!(
        "wz-ap-demo: BUILD FEATURES = [{}]",
        BUILD_FEATURES.join(" ")
    )
}

include!(concat!(env!("OUT_DIR"), "/build_features.rs"));

pub(crate) fn print_usage() {
    eprintln!("{ABOUT}");
    eprintln!();
    eprintln!("USAGE:");
    eprintln!("    wz-ap-demo (--listen <addr> | --connect <addr> [--reconnect] | --scout)");
    eprintln!("               [--key <keyexpr>]");
    eprintln!("               [--publish <keyexpr> --value <text>]");
    eprintln!("               [--delete <keyexpr>]");
    eprintln!("               [--queryable <keyexpr> --reply <text> | --reply-err <text>]");
    eprintln!("                                  [--reply-keyexpr <keyexpr>]...");
    eprintln!("               [--query <keyexpr> [--query-params <params>]");
    eprintln!("                                  [--query-attachment <k>=<v>[,<k>=<v>...]]");
    eprintln!("                                  [--query-after-ms <ms>]]");
    eprintln!("               [--declare-token <keyexpr>]");
    eprintln!("               [--liveliness-subscribe <keyexpr>]");
    eprintln!(
        "               [--advanced-subscribe <keyexpr> [--history-max <N>] [--advanced-recovery]]"
    );
    eprintln!("               [--advanced-publish <keyexpr> --value <text>]");
    eprintln!("               [--on-remote-subscriber-log]");
    eprintln!("               [--on-remote-queryable-log]");
    eprintln!("               [--on-remote-liveliness-log]");
    eprintln!("               [--on-query-reply-log]");
    eprintln!("               [--on-query-final-log]");
    eprintln!("               [--query-timeout-ms <ms>]");
    eprintln!("               [--sweep-cadence-ms <ms>]");
    eprintln!("    wz-ap-demo --sessions <file> [--coop-engine]");
    eprintln!("    wz-ap-demo --check-sessions <file> [--coop-engine]");
    eprintln!("    wz-ap-demo --device-requires <file> [--coop-engine]");
    eprintln!("    wz-ap-demo --driver-vocabulary");
    eprintln!();
    eprintln!("OPTIONS:");
    eprintln!("    --sessions <file>        start SEVERAL local sessions in this one process, one");
    eprintln!("                             per entry of the file's `sessions` list (JSON5):");
    eprintln!("                             name, mode (client|peer), transport");
    eprintln!("                             (unicast|multicast), an");
    eprintln!("                             optional zid (else the file's `zid`, else a random");
    eprintln!("                             one), and the one link the session holds:");
    eprintln!("                             connect.endpoints (tried in order), listen.endpoints");
    eprintln!("                             (one, with accept.max_sessions), or group.endpoint");
    eprintln!("                             (udp/<group>:<port>[#iface=<name|addr>], with");
    eprintln!("                             join_interval_ms and lease_ms). The keys and rules");
    eprintln!("                             are the deploy `sessions:` list's; a refusal names");
    eprintln!("                             the key path (sessions[1].group.endpoint) and the");
    eprintln!("                             process starts nothing. Each session prints its own");
    eprintln!("                             READY line, ends on its own, and closes on SIGINT or");
    eprintln!("                             SIGTERM; nothing is routed between sessions. Takes no");
    eprintln!("                             other flag but --coop-engine. A multicast session");
    eprintln!("                             needs the");
    eprintln!("                             `transport-multicast` build feature.");
    eprintln!("                             A unicast session may carry `driver: [..]`, the");
    eprintln!("                             traffic it generates once it serves. Roles and their");
    eprintln!("                             keys: publish (key; payload, payload_hex or");
    eprintln!("                             payload_bytes with fill zero|counter|seeded and seed;");
    eprintln!("                             period_ms or rate_per_s, a decimal; count,");
    eprintln!("                             duration_ms), replay (samples [{{ key, text or hex,");
    eprintln!(
        "                             captured_at_ms, mutation }}], timing declared|capture,"
    );
    eprintln!("                             gap_ms, speed, max_gap_ms, max_total_ms,");
    eprintln!("                             max_extend_bytes, max_extend_total_bytes), put");
    eprintln!("                             (key, payload), delete (key), subscribe (key), get");
    eprintln!("                             (key, timeout_ms), answer (key, reply), query (key,");
    eprintln!("                             period_ms, count, timeout_ms: a declared querier),");
    eprintln!("                             pull (key, period_ms, capacity: a buffered");
    eprintln!("                             subscriber drained every period), forward (key, to:");
    eprintln!("                             republish on another key), liveliness_token (key),");
    eprintln!("                             liveliness_subscribe (key, history), liveliness_get");
    eprintln!("                             (key, timeout_ms), scout (what, address, interface,");
    eprintln!("                             ttl, timeout_ms: print every Hello of the window;");
    eprintln!("                             `scouting-active`), advanced_publish (key, payload,");
    eprintln!("                             period_ms, count, cache, heartbeat_ms),");
    eprintln!("                             advanced_subscribe (key, history, history_age_ms,");
    eprintln!("                             recovery, periodic_ms) (both `advanced`),");
    eprintln!("                             group_member (group, member_id, lease_ms) and");
    eprintln!("                             group_view (group, member_id, lease_ms, size,");
    eprintln!("                             timeout_ms) (both `group`). Any role takes");
    eprintln!("                             after_ms, how long to hold it once the session is up.");
    eprintln!("                             A role the build lacks the feature for is refused by");
    eprintln!("                             key path. Each prints `DRIVER <role> ...` lines. Not");
    eprintln!("                             a deploy key.");
    eprintln!("                             A unicast session may carry `scouting: {{ multicast:");
    eprintln!(
        "                             {{ listen: true, address, interface, ttl }} }}`, zenoh's"
    );
    eprintln!("                             own keys, to answer Scouts on the group: a dialling");
    eprintln!("                             session answers as a client with no locator, a");
    eprintln!("                             listening one advertises the address it bound. Needs");
    eprintln!("                             the `scouting-responder` build feature. Not a deploy");
    eprintln!("                             key.");
    eprintln!("    --check-sessions <file>  judge the same document and start nothing: no socket");
    eprintln!("                             is opened. Exit 0 accepted, 2 refused (every refusal");
    eprintln!("                             by its key path, as --sessions prints them), 3 the");
    eprintln!("                             file cannot be read. The verdict is for THIS binary's");
    eprintln!("                             build features. Takes no other flag but");
    eprintln!("                             --coop-engine.");
    eprintln!("    --device-requires <file> judge the same document as --check-sessions and, when");
    eprintln!("                             it is accepted, print on stdout what a --sessions run");
    eprintln!("                             of it asks of the operating system: one JSON object");
    eprintln!("                             {{requires, may_require, unknown}} in the facility");
    eprintln!("                             words of the target-build manifest. Exit statuses as");
    eprintln!("                             --check-sessions. Takes no other flag but");
    eprintln!("                             --coop-engine.");
    eprintln!("    --driver-vocabulary     print, as JSON on stdout, every driver role of this");
    eprintln!("                             build with its keys (kind, required, default) and the");
    eprintln!("                             feature it needs; made from the table --sessions and");
    eprintln!("                             --check-sessions judge with. Takes no other flag.");
    eprintln!("    --config <file>          read a stock zenoh config file (JSON5) and expand the");
    eprintln!("                             keys this binary honours into the flags below before");
    eprintln!("                             a run mode is chosen, so the file's mode and");
    eprintln!("                             endpoints can select it. Prints which keys it read");
    eprintln!("                             and which reached this run, with the reason for each");
    eprintln!("                             that did not. The file is read as zenohd reads its");
    eprintln!("                             --config: a file that names no mode is a router,");
    eprintln!("                             the node's adminspace is hosted in every run-mode");
    eprintln!("                             that has one whatever the file says of");
    eprintln!("                             adminspace/enabled, and the storage host looks");
    eprintln!("                             plugins up by name whatever it says of");
    eprintln!("                             plugins_loading/enabled. Requires the");
    eprintln!("                             `zenoh-config` build feature");
    eprintln!("    --listen <addr>         acceptor mode (e.g. 127.0.0.1:7447); announces the");
    eprintln!("                             zenoh peer role on the wire");
    eprintln!("    --connect <a[,b..]>      initiator mode (HOST:PORT or tcp/|ws/HOST:PORT);");
    eprintln!("                             this is the zenoh client role — there is no");
    eprintln!("                             --client flag, and this is what to reach for");
    eprintln!("                             (a client that also listens is --client-node).");
    eprintln!("                             A comma-separated list is dialled in order and the");
    eprintln!("                             FIRST endpoint that opens wins, as zenoh's client");
    eprintln!("                             does with connect/endpoints");
    eprintln!("    --coop-engine            run the --listen / --connect session, the");
    eprintln!("                             --storage-host node, or the sessions");
    eprintln!("                             of a --sessions / --check-sessions /");
    eprintln!("                             --device-requires document, on the zenoh API over");
    eprintln!("                             the cooperative engine, not the tokio one; a flag or");
    eprintln!("                             a document key that run does not carry is refused by");
    eprintln!("                             name or key path.");
    eprintln!("                             Requires the `engine-coop` build feature");
    eprintln!("    --qos                    offer the QoS transport on --connect (UNIT ext 0x1;");
    eprintln!("                             per-(priority, reliability) SN conduits). Mutually");
    eprintln!("                             exclusive with --lowlatency, as upstream");
    eprintln!("    --lowlatency             offer the lowlatency transport on --connect");
    eprintln!("    --compression            offer per-batch lz4 compression on --connect");
    eprintln!("                             (Z_EXT_COMPRESSION 0x6; combinable with");
    eprintln!("                             --lowlatency, where the negotiated wrap");
    eprintln!("                             is inert on the lean wire, as upstream)");
    eprintln!("    --shm                    offer shared-memory transport (the SHM establishment");
    eprintln!("                             extension) in the handshake; a peer that does not");
    eprintln!("                             reflect it leaves SHM off and the link unaffected.");
    eprintln!("                             zenoh transport/shared_memory/enabled");
    eprintln!("    --tls-ca <pem>           root CA a tls/ dial verifies the listener's");
    eprintln!("                             certificate chain against (--connect, and the");
    eprintln!("                             --connect targets of --peer and --router-hat).");
    eprintln!("                             zenoh transport/link/tls/root_ca_certificate");
    eprintln!("    --tls-cert <pem>, --tls-key <pem>");
    eprintln!("                             certificate chain and private key a tls/ listen");
    eprintln!("                             presents (--listen, --peer, --router-hat). zenoh");
    eprintln!("                             transport/link/tls/listen_certificate and");
    eprintln!("                             listen_private_key");
    eprintln!("    --tls-connect-cert <pem>, --tls-connect-key <pem>");
    eprintln!("                             certificate chain and private key a tls/ dial");
    eprintln!("                             presents when the listener asks for one; its key");
    eprintln!("                             names the zid the dial proves (claim it with");
    eprintln!("                             --zid). Needs --tls-ca.");
    eprintln!("                             zenoh transport/link/tls/connect_certificate and");
    eprintln!("                             connect_private_key");
    eprintln!("    --tls-mtls               a tls/ listen of --peer or --router-hat asks every");
    eprintln!("                             client for a certificate that chains to --tls-ca,");
    eprintln!("                             and the key of the one it presents proves its zid.");
    eprintln!("                             zenoh transport/link/tls/enable_mtls");
    eprintln!("    --quic-ca <pem>, --quic-cert <pem>, --quic-key <pem>");
    eprintln!("                             the same three for quic/ links, which build their own");
    eprintln!("                             TLS 1.3 configuration from them");
    eprintln!("    --namespace <prefix>     prefix every key this --connect session sends with");
    eprintln!("                             <prefix>/ and strip it from what it receives (the");
    eprintln!("                             `namespace` build feature). zenoh namespace");
    eprintln!("    --batch-size <n>         InitSyn TX batch advertised to the peer (1..=65535,");
    eprintln!("                             default 65535). zenoh transport/link/tx/batch_size");
    eprintln!("    --lease-ms <ms>          OpenSyn session lease announced to the peer");
    eprintln!("                             (default 10000). zenoh transport/link/tx/lease");
    eprintln!("    --sn-resolution <8bit|16bit|32bit|64bit>");
    eprintln!("                             width of the frame sequence numbers the InitSyn");
    eprintln!("                             offers; the session takes the smaller of it and the");
    eprintln!("                             peer's (default the build's, 32bit).");
    eprintln!("                             zenoh transport/link/tx/sequence_number_resolution");
    eprintln!("    --tx-queue-size-control <n>, --tx-queue-size-real-time <n>,");
    eprintln!("    --tx-queue-size-interactive-high <n>, --tx-queue-size-interactive-low <n>,");
    eprintln!("    --tx-queue-size-data-high <n>, --tx-queue-size-data <n>,");
    eprintln!("    --tx-queue-size-data-low <n>, --tx-queue-size-background <n>");
    eprintln!("                             batches a link's queue holds for that priority");
    eprintln!("                             (1..=16, default 2).");
    eprintln!(
        "                             zenoh transport/link/tx/queue/size/data (and siblings)"
    );
    eprintln!("    --wait-before-drop-us <us>");
    eprintln!("                             how long a droppable message waits for room (default");
    eprintln!("                             1000). zenoh transport/link/tx/queue/congestion_control/drop/wait_before_drop");
    eprintln!("    --max-wait-before-drop-fragments-us <us>");
    eprintln!("                             how far a droppable fragment chain's deadline grows");
    eprintln!("                             (default 50000).");
    eprintln!("                             zenoh transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments");
    eprintln!("    --wait-before-close-us <us>");
    eprintln!("                             how long a blocking message waits before the session");
    eprintln!("                             closes (default 5000000).");
    eprintln!("                             zenoh transport/link/tx/queue/congestion_control/block/wait_before_close");
    eprintln!("    --tx-batching <true|false>");
    eprintln!("                             whether a session coalesces a burst into few frames");
    eprintln!("                             (default true); false sends each message as a frame");
    eprintln!(
        "                             of its own. zenoh transport/link/tx/queue/batching/enabled"
    );
    eprintln!("    --tx-batching-time-limit-ms <ms>");
    eprintln!("                             the longest a link's writer holds a burst back for");
    eprintln!("                             senders still adding to it (default the writer's");
    eprintln!("                             200 us; 0 holds nothing back).");
    eprintln!("                             zenoh transport/link/tx/queue/batching/time_limit");
    eprintln!("    --open-timeout-ms <ms>");
    eprintln!("                             how long one open of an endpoint, its dial and its");
    eprintln!("                             handshake, may take (default 10000).");
    eprintln!("                             zenoh transport/unicast/open_timeout");
    eprintln!("    --tx-queue-allocation <init|lazy>");
    eprintln!("                             whether a link's queue allocates every batch it may");
    eprintln!("                             hold when its session is established, or each when");
    eprintln!("                             first wanted (default lazy).");
    eprintln!("                             zenoh transport/link/tx/queue/allocation/mode");
    eprintln!("    --rx-max-message-size <bytes>");
    eprintln!("                             the largest message a session rejoins from fragments");
    eprintln!("                             (default 1073741824, read as at most the build's");
    eprintln!("                             reassembly slot).");
    eprintln!("                             zenoh transport/link/rx/max_message_size");
    eprintln!("    --rx-buffer-size <bytes>");
    eprintln!("                             the read storage each stream link pools, in");
    eprintln!("                             buffers of the widest batch (default 65535, one).");
    eprintln!("                             zenoh transport/link/rx/buffer_size");
    eprintln!("    --link-config <kind>#<k=v;...>");
    eprintln!("                             options every <kind> link takes unless its locator");
    eprintln!("                             names the same key (repeatable). tcp and tls");
    eprintln!("                             carry so_rcvbuf and so_sndbuf. zenoh");
    eprintln!("                             transport/link/<kind>/so_rcvbuf and so_sndbuf");
    eprintln!("                             unixpipe carries file_mask, the FIFO mode, decimal:");
    eprintln!("                             zenoh transport/link/unixpipe/file_access_mask");
    eprintln!("                             tls, quic and quic-datagram carry");
    eprintln!("                             close_link_on_expiration: a link closes when");
    eprintln!("                             its peer's certificate chain expires:");
    eprintln!("                             zenoh transport/link/tls/close_link_on_expiration");
    eprintln!("    --timestamping <bool>    whether THIS node stamps the un-timestamped data");
    eprintln!("                             it relays. zenoh timestamping/enabled, which is a");
    eprintln!("                             PER-ROLE default: a router stamps, a peer and a");
    eprintln!("                             client do not. Absent = that shipped default");
    eprintln!("    --drop-future-timestamp <bool>");
    eprintln!("                             what to do with a relayed Put whose timestamp is");
    eprintln!("                             further ahead than uhlc's 500ms drift bound: true");
    eprintln!("                             DROPS the message, false (the shipped default)");
    eprintln!("                             re-stamps it. zenoh");
    eprintln!("                             timestamping/drop_future_timestamp, which unlike");
    eprintln!("                             its sibling above is NOT per-role");
    eprintln!("    --metadata <json5>       free-form value this node's adminspace serves as");
    eprintln!("                             the `metadata` field of @/<zid>/<whatami>, in every");
    eprintln!("                             run-mode that hosts an adminspace. zenoh metadata");
    eprintln!("    --aggregation-subscribers <json5>");
    eprintln!("                             a list of key expressions: a subscriber whose key one");
    eprintln!("                             includes is declared as the first that does, one");
    eprintln!("                             declaration for every subscriber under it.");
    eprintln!("                             zenoh aggregation/subscribers");
    eprintln!("    --aggregation-publishers <json5>");
    eprintln!("                             the same for the subscribers interest a publisher");
    eprintln!("                             asks with. zenoh aggregation/publishers");
    eprintln!("    --stats-filters <json5>  a list of key expressions: every payload a session");
    eprintln!("                             of this node sends or receives is counted again");
    eprintln!("                             under each one its key meets, in the per-key");
    eprintln!("                             payload family of the metrics. Needs the");
    eprintln!("                             transport-stats build. zenoh stats/filters");
    eprintln!("    --plugin-search-dirs <json5>");
    eprintln!("                             the directories a --storage-host searches, in order,");
    eprintln!("                             for a plugin its plugins section names without a");
    eprintln!("                             __path__ (libwz_plugin_<name>.so); a list of paths");
    eprintln!("                             and kind specs (current_exe_parent, path).");
    eprintln!("                             Default: upstream's list.");
    eprintln!("                             zenoh plugins_loading/search_dirs");
    eprintln!("    --storage-host <addr>    storage-hosting mode: accept sessions on <addr>, host");
    eprintln!("                             the adminspace, and start and stop storages as");
    eprintln!("                             config writes (and the --plugins section) add and");
    eprintln!("                             remove them; no application I/O of its own. Requires");
    eprintln!("                             the `adminspace-config-hotreload` build feature");
    eprintln!("    --storage-host-dir <path>");
    eprintln!("                             keep the hosted storages on a filesystem volume");
    eprintln!("                             rooted here instead of in memory");
    eprintln!("    --storage-volume <path.so>");
    eprintln!("                             repeatable: load a storage volume from a shared");
    eprintln!("                             library; it is named by the id the library declares");
    eprintln!("    --storage-volume-config <id>=<config>");
    eprintln!("                             repeatable: the configuration of the loaded volume");
    eprintln!("                             <id>. A bare <config> is accepted only when exactly");
    eprintln!("                             one volume is loaded; an unknown id, or two configs");
    eprintln!("                             for one volume, fails the run");
    eprintln!("    --storage-gc-period-ms <ms>, --storage-gc-lifespan-ms <ms>");
    eprintln!("                             the garbage-collection period and lifespan every");
    eprintln!("                             hosted storage is created with (default 30 s and");
    eprintln!("                             86400 s); a non-number keeps the default, with a");
    eprintln!("                             warning");
    eprintln!("    --plugin <path.so>       repeatable: load a plugin library and list it in");
    eprintln!("                             the adminspace plugins leg");
    eprintln!("    --plugins <json5>        the plugins section the storage host starts its");
    eprintln!("                             storage manager from, applied at the first accepted");
    eprintln!("                             session (needs the `zenoh-config` build feature).");
    eprintln!("                             zenoh plugins");
    eprintln!("    --plugins-loading        look up by name a plugin the section names without a");
    eprintln!("                             __path__ (searching --plugin-search-dirs); without");
    eprintln!("                             it such a plugin is left unloaded. zenoh");
    eprintln!("                             plugins_loading/enabled");
    eprintln!("    --scout                  initiator mode with a DISCOVERED locator: emit a");
    eprintln!("                             multicast Scout on 224.0.0.224:7446 and dial the");
    eprintln!("                             locator the first peer Hello advertises. Mutually");
    eprintln!("                             exclusive with --listen / --connect. Requires the");
    eprintln!("                             `scouting-active` build feature");
    eprintln!("    --scout-timeout-ms <ms>  total --scout discovery budget, spent across repeated");
    eprintln!("                             Scout cycles (default 10000; requires --scout)");
    eprintln!("    --scout-addr <ip:port>   scouting socket to join instead of 224.0.0.224:7446");
    eprintln!("                             (zenoh scouting/multicast/address; requires --scout");
    eprintln!("                             or --scout-listen)");
    eprintln!("    --scout-iface <name>     interface the Scout joins and leaves by; default is");
    eprintln!("                             every interface the route picks (requires --scout)");
    eprintln!("    --scout-ttl <n>          multicast hop limit for Scout datagrams, default 1 =");
    eprintln!("                             one subnet (requires --scout)");
    eprintln!("    --scout-listen           the OTHER direction: answer Scouts on the group so");
    eprintln!("                             foreign nodes DISCOVER this one instead of being");
    eprintln!("                             told its endpoint (zenoh scouting/multicast/listen).");
    eprintln!("                             --peer, --router-hat OR the --connect client (which");
    eprintln!("                             answers as `client` advertising NO locator, as the");
    eprintln!("                             genuine client does); needs the");
    eprintln!("                             `scouting-responder` feature. The Hello says which");
    eprintln!("                             role the node runs as, so --router-hat answers");
    eprintln!("                             `router` -- which is what a stock client's default");
    eprintln!("                             autoconnect (`[\"router\"]`) asks for. It advertises");
    eprintln!("                             the node's own ADVERTISED SELF LOCATOR, and");
    eprintln!("                             --scout-addr/-iface/-ttl select the group it");
    eprintln!("                             answers on");
    eprintln!("    --router <a[,b..]>       the router mode: another spelling of --router-hat,");
    eprintln!("                             which it becomes before anything else reads the");
    eprintln!("                             command line. Requires the `routing-router` build");
    eprintln!("                             feature.");
    eprintln!("    --router-hat <a[,b..]>   ROUTER mode proper: the only run mode that announces");
    eprintln!("                             the zenoh router role on the wire, so a connecting");
    eprintln!("                             peer's linkstate graph tags this node as a router and");
    eprintln!("                             faces are partitioned by role. BINDS every address in");
    eprintln!("                             its comma-separated list, the way zenoh binds every");
    eprintln!("                             listen/endpoints member. --connect takes a");
    eprintln!("                             comma-separated list too. Needs `router-hat-router`.");
    eprintln!("    --peer <a[,b..]>         peer-MESH mode: bind EVERY listed address AND dial");
    eprintln!("                             every --connect target, holding both directions and");
    eprintln!("                             forwarding along the linkstate spanning tree. Both");
    eprintln!(
        "                             lists are comma-separated. Requires the `routing-peer`"
    );
    eprintln!("                             build feature. Announces the zenoh peer role.");
    eprintln!("    --client-node <a[,b..]>  a client that listens AND dials: the mesh of --peer,");
    eprintln!("                             binding every listed address and dialling every");
    eprintln!("                             --connect router, announcing the zenoh client role,");
    eprintln!("                             as upstream's client with listen endpoints does.");
    eprintln!("                             Requires --connect and the `routing-peer` feature.");
    eprintln!("    --peer-mode <linkstate|peer-to-peer>");
    eprintln!("                             zenoh routing.peer.mode — the SUBSYSTEM-wide peer");
    eprintln!("                             routing strategy; every peer AND router of the mesh");
    eprintln!("                             must agree. Default `linkstate` (what wz's data plane");
    eprintln!(
        "                             implements); `peer-to-peer` is zenoh's own default and"
    );
    eprintln!("                             switches the DISCOVERY plane so wz can learn and");
    eprintln!("                             gossip-autoconnect in a stock zenoh mesh. Requires");
    eprintln!("                             --peer.");
    eprintln!("    --connect-retry <i,m,f>  zenoh connect.retry — the re-dial schedule, as");
    eprintln!("                             <init_ms>,<max_ms>,<factor>. Default 1000,4000,2 for");
    eprintln!("                             a mesh node; a --reconnect client keeps pico's flat");
    eprintln!("                             1000,0,1 unless this says otherwise. max 0 = no");
    eprintln!("                             ceiling; factor 1 = a constant delay.");
    eprintln!("    --connect-timeout <ms>   zenoh connect.timeout_ms — how long the DIAL phase");
    eprintln!("                             gets. -1 (the mesh default) never gives up, 0 (the");
    eprintln!("                             client default) means one attempt, N gives up after");
    eprintln!("                             N ms. Read by --peer, --router-hat and --connect.");
    eprintln!(
        "    --scouting-delay <ms>    zenoh scouting.delay — how long a --peer's application"
    );
    eprintln!("                             waits for its dialled peers before it starts.");
    eprintln!("                             Default 500.");
    eprintln!("    --connect-scouted <bool> zenoh open.return_conditions.connect_scouted —");
    eprintln!("                             whether a --peer waits for its peers at all.");
    eprintln!("                             Default true.");
    eprintln!("    --connect-exit-on-failure <bool>");
    eprintln!("                             zenoh connect.exit_on_failure — whether spending that");
    eprintln!("                             budget with no session ENDS the process (exit 3).");
    eprintln!("                             Default false: a mesh node keeps its listener and");
    eprintln!("                             keeps re-dialing. Requires --peer or --router-hat.");
    eprintln!(
        "    --listen-timeout <ms>    zenoh listen.timeout_ms — the same budget for the BIND"
    );
    eprintln!("                             phase. Default 0: bind once, never retry.");
    eprintln!("    --listen-exit-on-failure <bool>");
    eprintln!(
        "                             zenoh listen.exit_on_failure — whether an address that"
    );
    eprintln!("                             never binds ENDS the process (exit 3). Default true;");
    eprintln!("                             false comes up on whichever addresses did bind.");
    eprintln!("    --listen-retry <i,m,f>   zenoh listen.retry — what paces the bind retries when");
    eprintln!("                             --listen-timeout allows any. Same triple as");
    eprintln!("                             --connect-retry; default 1000,4000,2.");
    eprintln!("    --max-sessions <N>       zenoh transport.unicast.max_sessions — how many peers");
    eprintln!("                             this node holds at once. A peer arriving at the bound");
    eprintln!("                             is refused before it enters the table; default 1000,");
    eprintln!("                             which is zenoh's own.");
    eprintln!("    --accept-pending <N>     --peer, --router-hat: how many inbound links may be");
    eprintln!("                             mid-handshake at once, upstream's accept_pending. A");
    eprintln!("                             link past it is closed at once; default 100.");
    eprintln!("    --accept-timeout-ms <ms> --peer, --router-hat: how long one inbound handshake");
    eprintln!("                             may take, upstream's accept_timeout, before its link");
    eprintln!("                             is closed; default 10000.");
    eprintln!("    --cpu-share <percent>    --router-hat: the CPU, in percent of one core, this");
    eprintln!("                             router may count on. Declaring it lowers the sessions");
    eprintln!("                             admitted to what the keepalives can serve at that");
    eprintln!("                             share, and a session past it is refused. Nothing");
    eprintln!("                             declared is nothing promised and no cap.");
    eprintln!("    --max-data-wait <ms>     --router-hat, with --cpu-share: the longest a frame");
    eprintln!("                             may wait for the session loop; bounds the sessions");
    eprintln!("                             further.");
    eprintln!("    --session-lifecycle      host the session lifecycle queries (the");
    eprintln!("                             `session-close-ingress` build feature): a GET on");
    eprintln!("                             @/<zid>/<role>/session/close/<peer-zid> closes the");
    eprintln!("                             WHOLE session with that peer (every link) and is");
    eprintln!("                             answered with one JSON verdict (closing / already_");
    eprintln!("                             closed / not_found / refused); on a router with");
    eprintln!("                             router-connect-reconcile the peer is not dialled");
    eprintln!("                             again. A GET on .../session/reset/<generation>/");
    eprintln!("                             <peer-zid> closes those sessions once per");
    eprintln!("                             generation (a repeat answers duplicate) and the");
    eprintln!("                             peer is dialled again. A GET on .../session/status/");
    eprintln!("                             <peer-zid> reads the links to that peer and, on a");
    eprintln!("                             router with router-connect-reconcile, the state of");
    eprintln!("                             each machine that holds it. On a router with");
    eprintln!("                             router-connect-reconcile a GET on .../session/open/");
    eprintln!("                             <peer-zid> asks the node to hold that peer, dialled");
    eprintln!("                             at the locators its link-state graphs hold for it");
    eprintln!("                             (a second open changes nothing). A GET on");
    eprintln!("                             @/<zid>/<role>/session/verbs lists the verbs bound.");
    eprintln!("                             Requires --peer or --router-hat.");
    eprintln!("    --node-declaration <file>");
    eprintln!("                             the node's declaration (TOML, the file a fixed node");
    eprintln!("                             is built from): each [[endpoint]] row whose role is");
    eprintln!("                             commander grants its verbs (open, close, reset,");
    eprintln!("                             status) to the commander whose zid the key of the");
    eprintln!("                             asking link proves. Without one, or with no commander");
    eprintln!("                             row, each verb is answered `refused`; the verbs query");
    eprintln!("                             still lists them, because the node knows them.");
    eprintln!("                             Requires --session-lifecycle.");
    eprintln!("    --router-link-weight <zid>=<weight>");
    eprintln!(
        "                             zenoh routing.router.linkstate.transport_weights — the"
    );
    eprintln!("                             weight this ROUTER advertises on its link to <zid>.");
    eprintln!("                             Repeatable, one destination each; 1..=65535, and the");
    eprintln!("                             zid is lowercase hex with no leading zero. Unset");
    eprintln!("                             links carry zenoh's default 100. Two entries naming");
    eprintln!("                             one destination are REFUSED, as a zenohd refuses");
    eprintln!("                             the same config. Requires --router-hat.");
    eprintln!("    --gateway-south <json5>  how this node partitions its south into subregions,");
    eprintln!("                             in the shape of the upstream gateway south value:");
    eprintln!("                             \"auto\" (the default), or a list of subregions, each");
    eprintln!("                             with filters on modes, zids, interfaces and region");
    eprintln!("                             names. A remote is placed in the first subregion it");
    eprintln!("                             matches, and every session announces the bound that");
    eprintln!(
        "                             gives it. Requires --router-hat, --peer, --client-node"
    );
    eprintln!("                             or a one-shot --connect, and the zenoh-config build");
    eprintln!("                             feature; refused on every other run mode and with");
    eprintln!("                             --reconnect.");
    eprintln!(
        "    --govern-multicast       hold this ROUTER's multicast group to the node's access"
    );
    eprintln!("                             control, rate and size policy, in both directions. A");
    eprintln!("                             group has no peer identity, so only a rule scoped by");
    eprintln!("                             link or interface and by key applies to it; a rule");
    eprintln!(
        "                             scoped by user, certificate or zid never does. Without"
    );
    eprintln!("                             it the group is left alone, as zenoh leaves it, and");
    eprintln!("                             the log says so. Requires --router-hat and the");
    eprintln!("                             `router-multicast-faces` and `access-acl-multicast`");
    eprintln!("                             build features; refused otherwise.");
    eprintln!("    --multicast-max-sessions <N>");
    eprintln!("                             how many members this ROUTER's multicast group holds");
    eprintln!("                             at once; the Join of a new member past it is ignored.");
    eprintln!("                             0 admits none. Default: no cap, the group's table of");
    eprintln!("                             32 rows. Requires --router-hat and the");
    eprintln!("                             `router-multicast-faces` build feature.");
    eprintln!("                             zenoh transport/multicast/max_sessions");
    eprintln!("    --multicast-locator udp/<group>:<port>[#iface=<name>]");
    eprintln!("                             the group this ROUTER's data-plane multicast face");
    eprintln!("                             joins (default udp/224.0.0.225:7452); the locator's");
    eprintln!("                             iface, ttl and join options apply, and a value that");
    eprintln!("                             is not a udp/ locator fails the run. Requires");
    eprintln!("                             --router-hat and `router-multicast-faces`");
    eprintln!("    --multicast-qos          offer per-priority QoS conduits on that group.");
    eprintln!("                             Requires --router-hat and `transport-qos`; without");
    eprintln!("                             the feature the plain group is offered, with a");
    eprintln!("                             warning. zenoh transport/multicast/qos/enabled");
    eprintln!("    --connect-after <ms>:<a[,b..]>");
    eprintln!("                             --router-hat: add these endpoints to the connect list");
    eprintln!("                             <ms> after start, as a runtime reconcile would.");
    eprintln!("                             Needs `router-connect-reconcile`; ignored with a");
    eprintln!("                             warning otherwise");
    eprintln!("    --zid <hex>              PIN this node's routing zid (else it is derived from");
    eprintln!("                             the listen port). REQUIRED for a non-IP listen, which");
    eprintln!("                             has no port to derive a distinct mesh id from.");
    eprintln!("    --autoconnect            gossip-autoconnect: DIAL peers discovered in the");
    eprintln!("                             link-state flood, growing the mesh past the static");
    eprintln!("                             --connect set (requires --peer). Off by default.");
    eprintln!("    --autoconnect-strategy <always|greater-zid>");
    eprintln!("                             tie-break for the above (requires --autoconnect).");
    eprintln!("                             `always` (default, and zenoh's default) dials every");
    eprintln!("                             admitted peer; `greater-zid` dials only when this");
    eprintln!("                             node's zid is the greater, so of a mutually-");
    eprintln!("                             discovering pair exactly one end dials.");
    eprintln!("    --scout-autoconnect <roles>");
    eprintln!("                             the OTHER autoconnect plane: keep scouting the");
    eprintln!("                             multicast group and DIAL each responder whose role");
    eprintln!("                             is in <roles> (comma-separated router/peer/client,");
    eprintln!("                             or `none` for the empty set). zenoh");
    eprintln!("                             scouting/multicast/autoconnect; requires --peer and");
    eprintln!("                             the `scouting-active` feature. --autoconnect above is");
    eprintln!("                             the GOSSIP plane and the two are independent, which");
    eprintln!("                             is how zenoh keeps them.");
    eprintln!("    --scout-autoconnect-strategy <spec>");
    eprintln!("                             tie-break for the above (requires");
    eprintln!("                             --scout-autoconnect). Either one strategy for every");
    eprintln!("                             target (`always` / `greater-zid`) or a per-TARGET");
    eprintln!("                             table, `to_router=always,to_peer=greater-zid` --");
    eprintln!("                             zenoh scouting/multicast/autoconnect_strategy, whose");
    eprintln!("                             value is per discovered role and not per node.");
    eprintln!("    --subscribe <keyexpr>    --peer, --client-node: declare a subscriber on");
    eprintln!("                             <keyexpr>; the declaration floods the mesh so a");
    eprintln!("                             --publish node's routes reach this one");
    eprintln!("    --unsubscribe-after-data undeclare that subscriber once it has received data,");
    eprintln!("                             so the undeclaration crosses the mesh with no timing");
    eprintln!("                             window. Needs --subscribe");
    eprintln!("    --max-links <N>          --peer: hold up to N links to one peer as ONE");
    eprintln!("                             session (dial it N times, e.g. --connect a,a); 0 or");
    eprintln!("                             a non-number falls back to 1 with a warning. Needs");
    eprintln!("                             `transport-multilink`. zenoh");
    eprintln!("                             transport/unicast/max_links");
    eprintln!("    --express-high, --low    --peer --publish: originate the data at priority");
    eprintln!("                             real_time with the express hint, or at background,");
    eprintln!("                             instead of the default data priority; mutually");
    eprintln!("                             exclusive (--express-high wins with a warning).");
    eprintln!("                             Takes effect on an aggregated QoS");
    eprintln!("                             session (--max-links > 1 with --qos). Needs");
    eprintln!("                             `transport-qos`");
    eprintln!("    --interest-timeout <ms>  --peer, --client-node: how long an interest this node");
    eprintln!("                             brokers for a client waits for the upstream's final");
    eprintln!("                             before the client is finalized anyway (default");
    eprintln!("                             10000). Needs `routing-interest-pending-gc`. zenoh");
    eprintln!("                             routing/interests/timeout");
    eprintln!("    --acl-deny <keyexpr>     --peer, --client-node: enforce access control with an");
    eprintln!("                             allow-default policy and one rule denying an inbound");
    eprintln!("                             Put on <keyexpr>; a denied Put is dropped, not");
    eprintln!("                             relayed. zenoh access_control");
    eprintln!("    --downsample <keyexpr>   --peer, --client-node: admit data on <keyexpr> at");
    eprintln!("                             most at a fixed rate, in both directions; faster");
    eprintln!("                             messages are dropped. zenoh downsampling");
    eprintln!("    --downsample-freq <hz>   that rate in Hertz (default 2; 0 drops everything)");
    eprintln!("    --downsample-link-protocol <name>");
    eprintln!("                             narrow the rule to links of one protocol (tcp, udp,");
    eprintln!("                             tls, quic, quic-datagram, serial, unixpipe,");
    eprintln!("                             unixsock-stream, vsock, ws); an unknown name fails");
    eprintln!("                             the run");
    eprintln!("    --downsample-interface <nic>");
    eprintln!("                             narrow the rule to links on that interface");
    eprintln!("    --max-payload <bytes>    --peer, --client-node: drop a message whose payload");
    eprintln!("                             and attachment exceed <bytes>, on every key and in");
    eprintln!("                             both directions; a non-number is ignored with a");
    eprintln!("                             warning. zenoh low_pass_filter");
    eprintln!("    --config-queryable       --peer, --client-node: host this node's adminspace,");
    eprintln!("                             answering a GET on @/<zid>/<role>/config with the");
    eprintln!("                             live configuration. zenoh adminspace/enabled;");
    eprintln!("                             a --config run adds it on every run-mode that");
    eprintln!("                             hosts its adminspace on it");
    eprintln!("    --config-writable        --peer, --client-node: host the config-write");
    eprintln!("                             subscriber on @/<zid>/<role>/config/**, so a remote");
    eprintln!("                             Put to a config key (e.g. .../config/acl-deny)");
    eprintln!("                             reconfigures the live node, when permitted below");
    eprintln!("    --config-write-permit    grant the write permission: a config write is");
    eprintln!("                             applied only with it and denied without it (--peer,");
    eprintln!("                             --client-node, --router-hat, --storage-host). zenoh");
    eprintln!("                             adminspace/permissions/write");
    eprintln!("    --no-admin-read          deny the read permission: the admin queryable then");
    eprintln!("                             answers a GET with nothing but its final (--peer,");
    eprintln!("                             --client-node, --router-hat, --storage-host). zenoh");
    eprintln!("                             adminspace/permissions/read");
    eprintln!("    --reconnect              long-lived reconnect-supervised lifecycle for the");
    eprintln!("                             initiator (requires --connect): on link loss, re-dial");
    eprintln!("                             (re-resolving a hostname) + replay the declaration");
    eprintln!("                             cache instead of exiting. Default is round-trip-then-");
    eprintln!(
        "                             exit. pico Z_FEATURE_AUTO_RECONNECT parity (client-only)"
    );
    eprintln!("    --key <keyexpr>          DECLARE subscriber keyexpr (e.g. demo/example)");
    eprintln!("    --publish <keyexpr>      publisher keyexpr literal (e.g. demo/test)");
    eprintln!("    --value <text>           publisher payload text (required with --publish)");
    eprintln!("    --delete <keyexpr>       delete-keyexpr publisher (R219 MsgDel body)");
    eprintln!("                             mutually exclusive with --publish; no --value");
    eprintln!("    --declare-id <N>         declare the --publish or --delete key once as");
    eprintln!("                             expression id <N> and send the burst under that id");
    eprintln!("                             instead of the key's text");
    eprintln!("    --publish-after-ms <ms>  hold the --publish or --delete burst this long after");
    eprintln!("                             the session is up, leaving the link idle until then");
    eprintln!("    --batch                  send that burst inside one TX batching window, so");
    eprintln!("                             its messages ride one frame");
    eprintln!("    --queryable <keyexpr>    register a queryable for the given pattern;");
    eprintln!("                             each inbound Request(Query) whose keyexpr matches");
    eprintln!("                             fires a callback that emits one Reply via --reply");
    eprintln!("    --queryable-complete     declare that queryable COMPLETE (QueryableInfo C");
    eprintln!("                             bit on the wire; the operand an AllComplete query");
    eprintln!("                             filters on). Default false, as zenoh and pico do");
    eprintln!("    --reply <text>           OK Put-form reply payload for the queryable");
    eprintln!("                             (--queryable requires this or --reply-err)");
    eprintln!("    --reply-keyexpr <ke>     repeatable; reply once per <ke>, under <ke>,");
    eprintln!("                             instead of under the query's keyexpr. A key");
    eprintln!("                             outside the query is refused unless the query");
    eprintln!("                             carries _anyke; each verdict is logged. Needs");
    eprintln!("                             --reply");
    eprintln!("    --reply-err <text>       answer with an ERR-form Reply carrying <text>");
    eprintln!("                             instead of --reply's OK one; the two are");
    eprintln!("                             mutually exclusive. Needs query-reply-err:");
    eprintln!("                             an OFF build answers NOTHING, not an OK reply");
    eprintln!("    --query <keyexpr>        send a single Request(Query) on this keyexpr");
    eprintln!("    --query-params <params>  put URL-style selector parameters on the Query");
    eprintln!("                             body (Q_P flag + slice) -- what a zenoh");
    eprintln!("                             selector spells after '?'. Requires --query");
    eprintln!("    --query-attachment <kv>  attach '<k>=<v>[,<k>=<v>...]' to the Query as a");
    eprintln!("                             ze_serializer kv sequence (ext 0x05). Requires");
    eprintln!("                             --query; INERT without query-attachment");
    eprintln!("    --query-after-ms <ms>    hold the one-shot Query this long after");
    eprintln!("                             Established, so a foreign queryable has time");
    eprintln!("                             to declare. Requires --query");
    eprintln!("                             literal once the session reaches Established");
    eprintln!("    --declare-token <keyexpr>");
    eprintln!("                             send a single Declare(DeclToken) on this keyexpr");
    eprintln!("                             literal once the session reaches Established");
    eprintln!("    --liveliness-subscribe <keyexpr>   [repeatable]");
    eprintln!("                             declare a liveliness subscriber on <keyexpr> (R280);");
    eprintln!("                             emits one Interest(KE|TO|R|F) on Established and");
    eprintln!("                             logs 'LIVELINESS SAMPLE slot=<n> PUT/DELETE' on every");
    eprintln!("                             matching peer DeclToken / UndeclToken arrival.");
    eprintln!(
        "                             Repeat for several subscribers on ONE session; slot=<n>"
    );
    eprintln!("                             is the argv position");
    eprintln!("    --liveliness-subscribe-history");
    eprintln!("                             declare the liveliness subscriber with history=true");
    eprintln!("                             (replay CURRENT alive tokens on subscription, not");
    eprintln!("                             just future declares); order-independent observer");
    eprintln!("    --liveliness-subscribe-on-sample <keyexpr>");
    eprintln!("                             declare ONE more liveliness subscriber (history=true)");
    eprintln!(
        "                             from inside the first one's callback, on the first PUT"
    );
    eprintln!("                             -- i.e. once this session already KNOWS a token. Logs");
    eprintln!(
        "                             'LIVELINESS SAMPLE slot=late'. The declare-time replay"
    );
    eprintln!("                             is the only thing that can serve it (R311y790/y791)");
    eprintln!("    --advanced-subscribe <keyexpr>");
    eprintln!("                             declare an AdvancedSubscriber on <keyexpr> whose");
    eprintln!("                             STARTUP HISTORY GET drains every matching publisher's");
    eprintln!("                             @adv cache, so a late joiner recovers what it missed;");
    eprintln!("                             logs 'ADVANCED SAMPLE' per delivered sample");
    eprintln!("                             (needs --features advanced; inert otherwise)");
    eprintln!("    --history-max <N>        cap that history GET at the newest N samples (_max=N)");
    eprintln!(
        "    --history-max-age <secs> bound it to the last <secs> seconds (_time=[now(-s)..])"
    );
    eprintln!("    --advanced-recovery      arm SAMPLE-DRIVEN retransmission: a forward gap in a");
    eprintln!("                             source's sequence numbers is buffered and back-filled");
    eprintln!("                             by an _sn=last+1.. GET, instead of reporting a MISS");
    eprintln!("                             and delivering past the hole");
    eprintln!("    --advanced-recovery-heartbeat");
    eprintln!("                             additionally arm the HEARTBEAT trigger: subscribe to");
    eprintln!("                             publishers' <ke>/@adv/pub/** beacons and issue a");
    eprintln!("                             BOUNDED _sn=last+1..hb GET when one reports ahead");
    eprintln!("                             (requires --advanced-recovery)");
    eprintln!("    --advanced-recovery-periodic <ms>");
    eprintln!("                             additionally arm the PERIODIC trigger: re-ask every");
    eprintln!("                             known source _sn=last+1.. every <ms>, whether or not");
    eprintln!("                             a gap was seen, so a lost LAST sample is recovered");
    eprintln!("                             (requires --advanced-recovery)");
    eprintln!("    --advanced-publish <keyexpr>");
    eprintln!(
        "                             declare an AdvancedPublisher on <keyexpr> with a sample"
    );
    eprintln!("                             cache and burst --value into it, then hold the cache");
    eprintln!("                             open so a late subscriber can still drain it");
    eprintln!("                             (needs --features advanced; inert otherwise)");
    eprintln!("    --advanced-publish-count <N>");
    eprintln!("                             samples in that burst (default 5)");
    eprintln!("    --cache-max <N>          the advanced publisher's cache depth");
    eprintln!("    --advanced-publish-heartbeat <ms>");
    eprintln!("                             arm that publisher's last-sequence-number heartbeat");
    eprintln!("                             at this period (> 0), so a subscriber learns of a");
    eprintln!("                             sample it never saw, the last of a burst included.");
    eprintln!("                             Requires --advanced-publish");
    eprintln!("    --group-join <group>     join the zenoh-ext group <group> (non-wild) and log");
    eprintln!("                             its view (needs the `group` build feature; inert,");
    eprintln!("                             with a warning, otherwise)");
    eprintln!("    --group-member-id <id>   this member's id in that group (default wz-member).");
    eprintln!("                             Requires --group-join");
    eprintln!("    --group-lease-secs <n>   the member lease, > 0 (default 18). Requires");
    eprintln!("                             --group-join");
    eprintln!("    --liveliness-get <keyexpr>");
    eprintln!("                             one-shot liveliness snapshot get on <keyexpr>;");
    eprintln!("                             emits one CURRENT Interest(KE|TO|R|C) on Established");
    eprintln!("    --liveliness-get-after-ms <ms>");
    eprintln!("                             hold that get <ms> after Established, so a foreign");
    eprintln!("                             token holder has time to declare first (a snapshot");
    eprintln!("                             only returns tokens that already exist)");
    eprintln!("                             and logs 'LIVELINESS GET REPLY' per alive token then");
    eprintln!("                             one 'LIVELINESS GET FINAL'");
    eprintln!("    --on-remote-subscriber-log");
    eprintln!("                             install a RemoteSubscriberRegistry callback that");
    eprintln!("                             logs 'REMOTE SUBSCRIBER DECLARED' on inbound");
    eprintln!("                             Declare(DeclSubscriber); paired with");
    eprintln!("                             'REMOTE SUBSCRIBER UNDECLARED' on UndeclSubscriber");
    eprintln!("    --on-remote-queryable-log");
    eprintln!("                             liveliness-equivalent for the queryable side");
    eprintln!("    --on-remote-liveliness-log");
    eprintln!("                             liveliness-equivalent for the DeclToken side");
    // R311y798 — the three matching knobs were undocumented here. `--matching-log`
    // (R311y347) and `--querier-matching-log` (R311y775) both shipped without a
    // usage line; adding the AllComplete companion without them would leave a
    // flag whose only documentation is the fixture that uses it.
    eprintln!("    --matching-log           install a Publisher matching listener on the");
    eprintln!("                             --publish keyexpr and log every TRANSITION");
    eprintln!("                             ('MATCHING STATUS ... matching=<bool>')");
    // R2578 — the COLD-ASK twin. Documented beside its sibling rather than
    // below the querier family: a reader choosing between them is choosing
    // between "transitions a peer causes" and "what a caller asking cold sees",
    // and that choice is only visible if the two lines sit together.
    eprintln!("    --matching-poll          POLL get_matching_status on the --publish");
    eprintln!("                             keyexpr, logging each CHANGE ('MATCHING POLL");
    eprintln!("                             ... matching=<bool>'); its first line reports");
    eprintln!("                             the build ('session-matching=on|off') because");
    eprintln!("                             a poll answers false both when the feature is");
    eprintln!("                             absent and when the transition has not landed");
    eprintln!("    --querier-matching-log <keyexpr>");
    eprintln!("                             the QUERYABLE-plane twin: a Querier on <keyexpr>");
    eprintln!("                             plus its matching listener, logging");
    eprintln!("                             'QUERIER MATCHING STATUS ...'");
    eprintln!("    --querier-matching-all-complete");
    eprintln!("                             add a SECOND querier on the SAME keyexpr whose");
    eprintln!("                             target is AllComplete, logging under");
    eprintln!("                             'QUERIER ALLCOMPLETE MATCHING STATUS ...'. Only a");
    eprintln!("                             COMPLETE queryable INCLUDING that keyexpr raises it");
    eprintln!("    --on-query-reply-log     install a ReplyRegistry callback that logs");
    eprintln!("                             'REPLY RECEIVED' on each inbound");
    eprintln!("                             Response(Reply|Err) for the --query rid");
    eprintln!("                             (requires --query)");
    eprintln!("    --on-query-final-log     install a ReplyRegistry on_final callback that");
    eprintln!("                             logs 'FINAL RECEIVED' when the matching");
    eprintln!("                             ResponseFinal terminates the reply chain");
    eprintln!("                             (requires --query)");
    eprintln!("    --query-timeout-ms <ms>  set a ReplyRegistry timeout for the outbound");
    eprintln!("                             Query's pending entry. When >0, the");
    eprintln!("                             on_final callback fires within");
    eprintln!("                             (timeout_ms + driver-loop-tick) of register");
    eprintln!("                             time if no peer Final arrives. 0 (default)");
    eprintln!("                             disables the timeout (requires --query)");
    eprintln!("    --sweep-cadence-ms <ms>  R264 sweep_task tick period in ms. Each tick");
    eprintln!("                             invokes ReplyRegistry::sweep_timed_out so");
    eprintln!("                             expired --query-timeout-ms entries fire their");
    eprintln!("                             on_final callback. Lower = tighter bound on");
    eprintln!("                             post-deadline wall-time at the cost of more");
    eprintln!("                             wake-ups. Must be > 0. Default 100");
    eprintln!("    --check-topology <file>  repeat once per node: read those stock-zenoh");
    eprintln!("                             config files as ONE deployment, say whether they");
    eprintln!("                             can form the network they describe, and exit");
    eprintln!("                             (0 = yes, 2 = no) WITHOUT starting anything. Names");
    eprintln!("                             a dial no node here listens on, two nodes claiming");
    eprintln!("                             one address, and a set of nothing but clients —");
    eprintln!("                             none of which a single config can be asked. The");
    eprintln!("                             files are read as the WHOLE deployment, so a");
    eprintln!("                             fragment's outward dials are reported as dangling");
    eprintln!("                             unless --check-topology-external names them.");
    eprintln!("                             Each file is read as --config reads it.");
    eprintln!("                             Nothing is resolved or probed. Requires the");
    eprintln!("                             `zenoh-config` build feature");
    eprintln!("    --check-topology-external <endpoint>");
    eprintln!("                             repeatable: an endpoint a node OUTSIDE this set");
    eprintln!("                             listens on, e.g. a stock zenohd somebody else");
    eprintln!("                             runs. Dials it answers stop being dangling, and");
    eprintln!("                             a set of nothing but clients stops being a defect");
    eprintln!("                             — that fragment is an ordinary deployment. Not");
    eprintln!("                             free: a declaration nothing dials, one the set");
    eprintln!("                             already listens on, and one that does not parse");
    eprintln!("                             are each reported, so widening cannot quietly");
    eprintln!("                             silence a typo. Every dial it answered is named");
    eprintln!("                             in the report, so a green verdict shows what it");
    eprintln!("                             assumed. Needs --check-topology");
    eprintln!("    --help, -h               print this help and exit");
    eprintln!();
    eprintln!("Exactly one of --listen / --connect / --scout is required.");
    eprintln!("At least one of --key / --publish / --delete / --queryable / --query / --declare-*");
    eprintln!("/ --on-remote-* must be supplied.");
}
