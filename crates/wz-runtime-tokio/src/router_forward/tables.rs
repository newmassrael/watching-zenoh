// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router's tables: what its routing decisions read, as one value a version of which a reader
//! holds ([`Tables`]). The forwarder reads and writes them through the holder its engine names
//! ([`wz_router_core::tables_hold::TablesHold`]).

use super::*;

/// What the router's routing decisions read: the hats, the faces and the stores a declaration
/// writes (`docs/router-task-per-face.md`, phase 0).
///
/// Upstream keeps these behind one lock, `TablesLock { tables: RwLock<Tables>, .. }`
/// (`zenoh/src/net/routing/dispatcher/tables.rs` @ `pub struct TablesLock`), and its data path reads
/// them under the read half. They are one struct here for the same reason: ONE lock round them,
/// and not one round each field.
///
/// A clone is a path copy (`docs/router-table-snapshots.md`, section 3): every large component,
/// each face's routing facts included, is behind an `Arc` that the clone shares, and a writer
/// reaches one through `Arc::make_mut`, which copies it only while another version holds it. A
/// version of the tables can then be published while the next is drafted, at the cost of copying
/// what the draft writes and nothing else. The memos and each face's runtime are shared and never
/// copied: neither is a version of anything (section 3 (b) and (c)).
///
/// What is NOT here, and why: the pending-query table, the group's subscriber set, the interceptor
/// chains and their caches, and the counters. The data path WRITES those (a query allocates an
/// entry, a Push fills a cache, every message counts), so under a read lock each needs a lock or an
/// atomic of its own, which is a later phase's decision and not a grouping's.
///
/// `pub` in a crate-private module: the forwarder's public impls are bounded by the holder of
/// these tables, and a bound names only a type as visible as the items it bounds. Nothing outside
/// the crate can name it.
#[derive(Clone)]
pub struct Tables<F: FaceIo, L: RouterEngine> {
    /// R2867 (open-debt item 751, step 3a) — one hat per region, keyed as the
    /// pin keys its hats
    /// (`zenoh/src/net/routing/dispatcher/tables.rs` @ `pub hats: RegionMap<Box<dyn HatTrait + Send + Sync>>,`).
    /// Built from the regions the pin's router builds, not from a list. The
    /// MESH regions are `North` (the routers, zenoh's `routers_net`) and
    /// `South { 0, Peer }` (the peers, the graph this router still runs full
    /// link-state over), reached through [`mesh_hat`](RouterForwarder::mesh_hat). R2873
    /// (step 3d) adds the LEAF regions' broker hats to the same map —
    /// `South { 0, Client }` and `Local` — reached through
    /// [`broker_hat`](RouterForwarder::broker_hat).
    pub(super) hats: RegionMap<Hat<F, L>>,
    /// The mode this node runs as, which decides what each region's hat is
    /// ([`hat_kind`]) and so which regions are leaves, which are peers' and
    /// which are routers'. It is fixed at construction: the hats are built from
    /// it. A router, a peer and a client node each pass their own mode, and the
    /// north hat follows it: the router hat, the peer hat or the client hat
    /// (`docs/peer-region-hats.md`, sections 3 and 15).
    pub(super) node_mode: WhatAmI,
    /// The keys every table of this router hashes a remote's key under (a keyexpr, an id a remote
    /// gave), drawn once when the router is built: a remote that could compute the hashes could
    /// fill one bucket. Held here so that a hat made later hashes as the others do.
    pub(super) keys: RemoteKeyHasher,
    /// How this router's south is partitioned into subregions, and so which
    /// regions [`hats`](Self#structfield.hats) holds and which one each face lands in
    /// ([`RouterForwarder::with_south_partition`]). `Auto` is the pin's preset
    /// and every router's default.
    pub(super) partition: SouthPartition,
    /// Whether the writer keeps what it routes through its own draft: a write that moves what a
    /// route memo is read from first gives its draft a memo of its own, published with the draft
    /// (`docs/router-table-snapshots.md`, section 6.9). Every hat is built with it. Off: it waits
    /// for the measurement of how often a writer routes through its draft, which a test build turns
    /// it on for (`RouterForwarder::with_draft_route_memos`).
    pub(super) keeps_draft_routes: bool,
    /// Held faces keyed by id, each carrying its send seam, its tier, and (once
    /// its zid is known) its graph link. One id-keyed map across BOTH tiers
    /// (the `RouterFaceState.tier` says which net), so the flood can scope to a
    /// single net by filtering this map.
    ///
    /// Each face behind an `Arc` of its own, so that a clone of the tables copies the map's
    /// entries and not the faces' alias tables; a write to one face goes through
    /// [`face_mut`](Self::face_mut). Held by id and by tier in a [`FaceTable`], persistent, so a
    /// fan-out into one tier visits that tier's faces and a write of one face under `snapshot`
    /// copies the path to it (`router_forward/face_table.rs`).
    pub(super) faces: FaceTable<F, L>,
    /// `resource-snapshot` — what the receive paths of the faces that have gone had counted when
    /// they went, retired in the step that removes the face, so the router's reading
    /// ([`RouterMessagesView::reading`]) never falls when a link does and a reader may take
    /// windows by subtraction.
    #[cfg(feature = "resource-snapshot")]
    pub(super) receive_ledger: Arc<wz_session_core::resource_snapshot::BuildReceiveLedger>,
    /// The joined aggregated links of the sessions in [`Self::faces`]: a second or
    /// later physical link of a peer's session is not a face of its own, so the
    /// table above holds only the primary. Two readers: a frame that arrives on a
    /// joined link is routed as its session's primary face's
    /// ([`FrameRun`]), and a lifecycle close orders EVERY link to a
    /// peer closed ([`RouterForwarder::lifecycle_directory`]), the joined ones as well as
    /// the registered one.
    pub(super) joined_links: Arc<HashMap<FaceId, JoinedLink<F>>>,
    /// Queryables HOSTED BY THIS ROUTER (§5.23 `adminspace-router-linkstate`) —
    /// e.g. the built-in admin queryable on `@/<self-zid>/router/**`. The
    /// router-idiom `derive-not-store` analogue of the retired peer forwarder's
    /// `local_queryables`: the store FEEDS the cross-tier
    /// derive (`derived_cross_tier_qabl_info`
    /// / [`derived_cross_tier_qabls_into`](RouterForwarder::derived_cross_tier_qabls_into)), so
    /// a self-hosted queryable advertises into BOTH meshes + re-advertises to
    /// late-joining tree children UNIFORMLY with `client_qabls` and the multicast
    /// group-sub aggregate (the proven self-sourced-into-derive precedents). A GET
    /// whose only match is a self-hosted queryable self-dispatches to its handler
    /// at the `route_request` empty-route tail (self is
    /// excluded from the routing targets). Always compiled (like `client_qabls`);
    /// the `adminspace-router-linkstate` cfg gates only the demo registration + the
    /// session-core answerer, so an unused registry is a harmless empty no-op.
    pub(super) local_queryables: Arc<Vec<HostedQueryable<L>>>,
    /// R2393 (§5.21 `router-connect-reconcile`) — subscribers HOSTED BY THIS ROUTER,
    /// the Push-plane twin of [`local_queryables`](Self#structfield.local_queryables).
    ///
    /// Until this round the router could be ASKED things (an admin GET reaches
    /// [`register_local_queryable`](RouterForwarder::register_local_queryable)) and could not be
    /// TOLD anything: there was no way for a host to receive a Put, which is why the
    /// runtime connect-list reconcile had exactly one producer, a one-shot CLI timer.
    /// The retired single-net forwarder carried this from R311y46 (§5.23 Phase 3a); the
    /// router had only half the pair, and the asymmetry was invisible until something
    /// needed the other half. (This line first cited R311y146, which IS a real
    /// round in this file — the FUTURE-mode subscriber-interest store and the
    /// pub-before-sub close — and not the one that built the peer twin. A wrong
    /// citation that resolves to something plausible is the kind a reader confirms
    /// rather than catches.)
    ///
    /// A host subscriber is the FOURTH contributor to
    /// `self_advertises_sub_into`, beside client
    /// subs, group subs and opposite-mesh natives — so it advertises by the SAME
    /// derive every other contributor uses rather than through a parallel path, and
    /// self is still never stored in either mesh's table.
    pub(super) local_subscribers: Arc<Vec<HostedSubscriber<L>>>,
    /// The id the next declaration of the node's own face gets in the `Local` hat's stores, which
    /// is keyed by declaration id as a client's is. Counts from 1; only the node's own face uses
    /// it, so it cannot meet the id a client chose.
    pub(super) next_hosted_id: u64,
    /// The token keys this node has advertised into each mesh region, which is what a retraction
    /// withdraws. The token plane is the one that is filtered by the pin's inter-region filter,
    /// whose answer moves with things no declaration changes (which neighbours are gateways of a
    /// region, and the tree that routes a declaration): a node that advertised a token when it
    /// was the only gateway it knew of, and then learned of a gateway with a larger zid, would
    /// find "advertised before" false on the withdrawal if it recomputed it, and would leave its
    /// copy alive in every node it told. Upstream keeps what it propagated (`local_tokens`) and
    /// withdraws that; this is the same, by region. Only a writer of the tables records what it
    /// advertised, so the map needs no lock of its own.
    ///
    /// It grows by one key per token a client holds, and every token declaration records into it,
    /// so it is persistent as the client stores are: a write under the snapshot value copies one
    /// path of it and not every key advertised before (`docs/router-table-snapshots.md` § 6.5).
    #[cfg(feature = "routing-token-tables")]
    pub(super) advertised_tokens: PersistentMap<String, PersistentSet<String>>,
    /// FUTURE-mode subscriber-interest store (R311y146) — which CLIENT faces
    /// declared a FUTURE (`f()`) subscriber `Interest`, and which
    /// `DeclareSubscriber`s wz has pushed back to them (zenoh's per-`FaceState`
    /// `remote_interests` + `face_hat.local_subs`). The CURRENT half of the
    /// handshake is [`respond_to_interest`](RouterForwarder::respond_to_interest)'s dump; this
    /// is the FUTURE half: a subscriber learned LATER
    /// ([`declare_subscriber`](RouterForwarder::declare_subscriber)) is
    /// proactively pushed via [`push_future_subscription`](RouterForwarder::push_future_subscription)
    /// so a pub-BEFORE-sub publisher's write-filter deactivates. FaceId-keyed leaf
    /// state, so [`deregister`](FaceForwarder::deregister) MUST purge it BEFORE its
    /// linkless early-return (OBLIGATION 1), like `client_subs`. SUBS plane only
    /// (the QABL future-push is the value-aware [`future_qabls`](Self#structfield.future_qabls)).
    pub(super) future_subs: Arc<FutureSubStore>,
    /// The publishers, queriers and liveliness subscribers of the node's own session,
    /// `(id, keyexpr, plane)`, as they asked for subscribers, queryables or tokens of their key: a
    /// PEER node sends each as an interest to the routers it is linked to, and again to one that
    /// comes up later, as upstream's peer hat repropagates its interests on a new face
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @ `fn repropagate_interests`). A router has
    /// no router to ask and keeps the first two for the admin legs alone.
    pub(super) own_interests: Arc<Vec<OwnInterest>>,
    /// The QUERYABLE-plane FUTURE store (R311y150) — the value-aware twin of
    /// [`future_subs`](Self#structfield.future_subs): a queryable learned LATER
    /// ([`declare_queryable`](RouterForwarder::declare_queryable)) is proactively
    /// pushed via [`push_future_queryable`](RouterForwarder::push_future_queryable) so a
    /// querier-BEFORE-queryable querier's write-filter deactivates, and a
    /// completeness flip re-pushes the same id. Same OBLIGATION-1 purge as
    /// `future_subs`.
    pub(super) future_qabls: Arc<FutureQablStore>,
    /// §5.21 routing-token-tables (slice-4) — the liveliness-TOKEN FUTURE store,
    /// the token twin of [`future_subs`](Self#structfield.future_subs) (both
    /// `FutureInterestStore<()>` — tokens carry no value). A CLIENT face's FUTURE
    /// (`f()`) TOKEN interest is stored here so a token learned LATER
    /// ([`declare_token`](RouterForwarder::declare_token))
    /// is proactively pushed via [`push_future_token`](RouterForwarder::push_future_token). The
    /// CURRENT dump ([`dump_interest_tokens`](RouterForwarder::dump_interest_tokens)) is the
    /// FIRST reader of the token tables — it makes the slice-1/2/3 bubble observable.
    /// Same OBLIGATION-1 purge as `future_subs`. The withdraw->notify twin of
    /// `undeclare_push_subs` — [`undeclare_push_token`](RouterForwarder::undeclare_push_token) —
    /// is WIRED (slice-5) at all 5 token-removal sites (graceful mesh/client withdraw,
    /// ungraceful detach, id-reuse displacement, client face-down), so a future-push
    /// reader IS told a token withdrew: the liveliness stale-live residual is CLOSED.
    #[cfg(feature = "routing-token-tables")]
    pub(super) future_tokens: Arc<FutureSubStore>,
    /// The key of each subscriber, queryable and token a face of a mesh region declared, by the
    /// id the face numbered it ([`MeshDeclaredIds`]).
    pub(super) mesh_ids: Arc<MeshDeclaredIds>,
    /// Where what the router sends to its own `Local` face goes. The face is no transport: it is
    /// the session of the program that holds the router, and a message for it is handed to this
    /// sink, which must not call back into the router with the tables held (the program's
    /// dispatcher takes it from a queue). `None` until a program attaches one, and a message for
    /// the face is then dropped, as one for a face that is gone is.
    pub(super) local_face_sink: Option<LocalFaceSink>,
}
