// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Round C — per-deploy multicast-transport JOIN parameters.
//!
//! The inputs the multicast drive loop packs into each outbound JOIN frame
//! (`sources/codecs/join.scxml` body = version + cbyte + zid + lease +
//! next-sn), plus the periodic-emit cadence. Pure owned value type; the `zid` is
//! a [`crate::session_zid::SessionZid`], held by value on every profile. The
//! multicast sibling of
//! `crate::scout_params::ScoutParams` (active scouting) and
//! [`crate::session_init_params::SessionInitParams`] (unicast handshake) —
//! kept separate so the handshake-free multicast transport does not couple
//! to either the scouting bundle or the unicast handshake bundle.
//!
//! JOIN is the multicast transport's peer-announcement beacon (session-fsm
//! §3.1/§3.2): unlike unicast (INIT/OPEN handshake) a peer simply
//! multicasts a periodic JOIN carrying its identity + lease, and group
//! members admit it (`MulticastDispatcher::ingest_join`). So these params
//! describe THIS peer's self-advertisement, not a negotiation.

use wz_codecs::whatami::WhatAmI;

use crate::session_zid::SessionZid;

/// R311kq — the PROTOCOL default an omitted JOIN `sn_res` / `batch_size`
/// optional means (zenoh-pico `_Z_DEFAULT_RESOLUTION_SIZE`, protocol/
/// definitions/core.h:22; decode fills it when the S flag is absent,
/// codec/transport.c:155-157). Distinct from any per-deploy CONFIG
/// default: pico's `make_join` advertises (S=1) exactly when its config
/// departs from these protocol constants, so "omitted" is a wire
/// statement of "I run the protocol defaults", not "match me locally".
pub const PROTOCOL_DEFAULT_RESOLUTION: u8 = 0x02;

/// R311kq — the protocol-default multicast batch size an omitted JOIN
/// `batch_size` optional means (zenoh-pico
/// `_Z_DEFAULT_MULTICAST_BATCH_SIZE`, protocol/definitions/core.h:21).
/// NOTE: pico's shipped CONFIG default (`Z_BATCH_MULTICAST_SIZE`,
/// CMakeLists 2048) differs from this protocol constant — a default-built
/// pico therefore always advertises S=1 in its JOIN. The value is
/// [`crate::peer_init_caps::DEFAULT_MULTICAST_BATCH_SIZE`], which the passive
/// reader of a JOIN applies as well.
pub const PROTOCOL_DEFAULT_BATCH_SIZE: u16 = crate::peer_init_caps::DEFAULT_MULTICAST_BATCH_SIZE;

/// Pack the JOIN resolution cbyte: `seq_num_res` in bits 0-1,
/// `req_id_res` in bits 2-3 (zenoh-pico `_z_join_encode`,
/// codec/transport.c:54-56). The `join` codec carries the byte opaque
/// ("host decomposes", join.scxml); these two helpers are that host
/// decomposition's single home.
pub fn pack_res_cbyte(seq_num_res: u8, req_id_res: u8) -> u8 {
    (seq_num_res & 0x03) | ((req_id_res & 0x03) << 2)
}

/// Unpack a JOIN resolution cbyte into `(seq_num_res, req_id_res)` —
/// the decode twin of [`pack_res_cbyte`] (zenoh-pico `_z_join_decode`,
/// codec/transport.c:150-152).
pub fn unpack_res_cbyte(cbyte: u8) -> (u8, u8) {
    (cbyte & 0x03, (cbyte >> 2) & 0x03)
}

/// Inputs for each outbound multicast JOIN frame plus the periodic-emit
/// cadence.
///
/// No protocol version: a JOIN announces the protocol's
/// ([`wz_codecs::wire_const::PROTOCOL_VERSION`]), for the reason
/// [`crate::session_init_params::SessionInitParams`] gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MulticastParams {
    /// This peer's role (Router / Peer / Client). The JOIN encoder
    /// projects it to the cbyte's 2-bit wire form via [`WhatAmI::to_wire`]
    /// (`join` codec `set_whatami`) at the codec edge — the typed role is
    /// stored, not a pre-encoded wire byte (the unicast
    /// [`crate::session_init_params::SessionInitParams::whatami`] is now
    /// the same type, so the two no longer disagree on form). A multicast
    /// peer advertises what it IS (typically Peer), not what it is looking
    /// for (contrast `crate::scout_params::ScoutParams::what`, a search
    /// mask).
    pub whatami: WhatAmI,
    /// This peer's own zenoh id. The drive loop packs
    /// `zid_len - 1` into the JOIN cbyte high nibble and appends the bytes;
    /// it is the key group members admit the peer under (the §3.2
    /// per-peer-table key).
    pub zid: SessionZid,
    /// The lease window this peer advertises in its JOIN (milliseconds).
    /// Group members hold the peer alive for at least this long after each
    /// JOIN; the local sweep lease (`crate::multicast_dispatch::MulticastConfig::lease_ms`)
    /// is the symmetric inbound side (how long THIS node holds OTHER peers).
    /// R311kr — a whole-second value rides the wire in SECONDS under the
    /// JOIN `T` header flag (zenoh-pico `make_join` parity); the glue owns
    /// that projection, so this field stays milliseconds on both sides.
    pub lease_ms: u64,
    /// Period between this peer's outbound JOINs (milliseconds; zenoh
    /// default 2500). The drive loop owns this cadence — the periodic JOIN
    /// is the multicast liveness beacon, which a zenoh preset's group sends
    /// alone, and between which a pico preset's group keeps itself alive as
    /// a link does ([`Self::keep_alive`]).
    pub join_interval_ms: u64,
    /// A1b — this node's 2-bit `seq_num_res` wire code (the SN ring width,
    /// [`crate::sn::mask_from_res`]; wz default `0x02` = 28-bit, matching
    /// the unicast `SessionInitParams::seq_num_res` fixture default and
    /// zenoh-pico's `Z_SN_RESOLUTION`). Multicast peers must agree on the
    /// resolution (there is no negotiation — §3.2 rejection rules drop a
    /// JOIN advertising a different one, zenoh-pico
    /// `_z_multicast_handle_join_inner` incompatible-config refuse); a JOIN
    /// that omits the optional advertises [`PROTOCOL_DEFAULT_RESOLUTION`]
    /// (R311kq — the PROTOCOL default, not this local value; pico decode
    /// semantics).
    pub seq_num_res: u8,
    /// R311kq — this node's 2-bit `req_id_res` wire code (request-id
    /// resolution; JOIN resolution-cbyte bits 2-3, [`pack_res_cbyte`]).
    /// The multicast mirror of
    /// [`crate::session_init_params::SessionInitParams::req_id_res`];
    /// group-agreed like `seq_num_res` (zenoh-pico
    /// `_z_multicast_handle_join_inner` refuses a JOIN advertising a
    /// different one — same incompatible-config guard).
    pub req_id_res: u8,
    /// R311ko — the group-wide outbound frame budget in bytes (zenoh-pico
    /// `Z_BATCH_MULTICAST_SIZE`, CMake default 2048): a data emission whose
    /// encoded `T_MID_FRAME` exceeds this re-frames as a `T_MID_FRAGMENT`
    /// chain (`crate::frame_encode::multicast_frame_or_fragments`).
    /// Group-agreed like `seq_num_res` — multicast has no negotiation, so
    /// a JOIN advertising a DIFFERENT batch size is dropped (zenoh-pico
    /// `_z_multicast_handle_join_inner` incompatible-config refuse), and a
    /// JOIN that omits the optional advertises
    /// [`PROTOCOL_DEFAULT_BATCH_SIZE`] (R311kq). The unicast
    /// counterpart is the negotiated-min
    /// `SessionLinkActions::negotiated_batch_mtu`; here the budget is a
    /// per-deploy constant, held to the link's datagram where a frame is cut
    /// ([`Self::batch_on`]).
    pub batch_size: u16,
    /// R311y227 (transport-qos) — whether THIS node offers the per-priority QoS
    /// conduit on the group: its JOIN carries the `ext_qos` advertisement
    /// (`Box<[PrioritySn; NUM]>`, zenoh `Join.ext_qos`) and its data frames ride
    /// the per-priority conduits with an on-frame `ext_qos`. `false` = the
    /// pico-faithful 2-channel default (zenoh-pico multicast is ALWAYS non-qos —
    /// its JOIN sends `_is_qos = false`, `src/transport/multicast/transport.c:125`),
    /// byte-identical to the pre-QoS wire. Group-agreed (zenoh's multicast QoS is
    /// a deployment-wide choice): a qos node emits qos frames a non-qos / pico
    /// receiver would reject, so the JOIN validator refuses a qos/non-qos
    /// MISMATCH (C2). The field is unconditional (a plain bool) but only ever
    /// `true` under `transport-qos` — a build without the feature has no
    /// per-priority conduit to offer, so the emit / JOIN paths keep it inert.
    /// R311y232 (ACTIVATION) — sourced at the transport spawn seam from the deploy's
    /// multicast-QoS choice (the AP `spawn_router_mcast_egress` / `_ingress` `qos`
    /// param, driven by the demo `--multicast-qos` flag; the MCU multicast_drive
    /// stays `false`, no `transport-qos`). This is the wz analogue of zenoh
    /// `transport.multicast.qos.enabled` — a knob DISTINCT from unicast:
    /// `QoSMulticastConf` defaults `false` (commons/zenoh-config defaults.rs:234)
    /// where `QoSUnicastConf` defaults `true`, and zenoh's multicast manager reads
    /// `config.multicast.is_qos` on its own (multicast/establishment.rs:54,
    /// manager.rs:40), NOT the unicast `is_qos`. So the multicast offer does NOT
    /// reuse the unicast `WzConfig.qos` (an earlier ACTIVATION sketch's premise,
    /// corrected by direct-read). Absent `transport-qos` the whole per-priority
    /// conduit is elided, so the seam forces `false` and the wire stays the
    /// pico-faithful 2-channel default.
    pub is_qos: bool,
    /// `transport/multicast/compression/enabled` — whether this group's datagrams are batches
    /// with the one-byte `BatchHeader` and, when it pays, an lz4-compressed payload (zenoh
    /// 1.10.2 reads the key into the multicast manager,
    /// `io/zenoh-transport/src/multicast/manager.rs` @ `self = self.compression(*config.transport().multicast().compression().enabled());`;
    /// 1.10.1 never did). The same wrap as the unicast session's
    /// (`crate::compression`, a build with `transport-compression` has it), but with no
    /// negotiation to switch it on: multicast has no
    /// handshake, so every member of a group must run the same setting, as for `batch_size`
    /// and `is_qos`, and a peer that does not reads the header byte as the start of a
    /// message. A plain bool, inert without the `transport-compression` feature (the key is
    /// then refused where the configuration is read, not carried here).
    pub compression: bool,
    /// R2929 — the group link's transmission queue: per-priority sizes and the
    /// congestion waits. Upstream builds a multicast link's pipeline from the
    /// same manager configuration a unicast link's comes from
    /// (`io/zenoh-transport/src/multicast/link.rs` @ `let tpc = TransmissionPipelineConf {`),
    /// so it is the same type the unicast
    /// [`SessionInitParams::tx_queue`](crate::session_init_params::SessionInitParams::tx_queue)
    /// is. A loop with no queue ignores it, as the MCU loop does: zenoh-pico's
    /// multicast TX writes straight to the socket.
    pub tx_queue: crate::session_init_params::TxQueueConf,
    /// The group link's inbound configuration, the same type the unicast
    /// [`SessionInitParams::link_rx`](crate::session_init_params::SessionInitParams::link_rx)
    /// is: upstream builds a multicast transport's defragmentation buffers from
    /// the manager's one `defrag_buff_size`
    /// (`io/zenoh-transport/src/multicast/transport.rs` @ `self.manager.config.defrag_buff_size,`).
    pub link_rx: crate::session_init_params::LinkRxConf,
    /// `transport/multicast/max_sessions`: how many members this node holds on the group at
    /// once, or `None` for no cap of the deploy's own. zenoh reads the key into its multicast
    /// manager (`io/zenoh-transport/src/multicast/manager.rs` @
    /// `self = self.max_sessions(config.transport().multicast().max_sessions().unwrap());`) and
    /// holds every group to it, 1000 unless the configuration states another; zenoh-pico has no
    /// such key, and its member list is bounded by its allocator, so a pico preset and an MCU
    /// session state `None` and their table's rows are the bound. A host builds its dispatcher's
    /// cap from this (`MulticastConfig::with_max_sessions`).
    pub max_sessions: Option<usize>,
    /// The value of every policy the group's machines read: the snapshot the group's creator
    /// resolved for it, as [`SessionInitParams::policy`](crate::session_init_params::SessionInitParams::policy)
    /// is a unicast session's. The drive loop, its writer and the group's session read a policy
    /// here and never from the build. A target with no operating system that widens no domain
    /// holds the snapshot in no byte, so a slot that holds these parameters does not grow.
    pub policy: crate::policy::SessionPolicy,
    /// The value of every limit the group's machines read: the snapshot of limits the group's
    /// creator resolved with [`Self::policy`], as
    /// [`SessionInitParams::limits`](crate::session_init_params::SessionInitParams::limits) is a
    /// unicast session's. The group's queue ([`Self::tx_queue`]) is made from it. A build that
    /// allows each limit one value holds it in no byte.
    pub limits: crate::limits::SessionLimits,
}

/// Whose rule a node judges the Join of a group member by: the group's `group-join-rule`, read
/// from its snapshot ([`MulticastParams::join_rule`]). Both upstreams admit an unknown
/// member only when its protocol version, its two resolutions and its batch size are the node's
/// own (zenoh `io/zenoh-transport/src/multicast/rx.rs` @ `if join.batch_size != batch_size {`,
/// zenoh-pico `src/transport/multicast/rx.c` @ `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)) {`),
/// so a member of the other preset's default batch (8,192 against 2,048) is not read by either.
/// They part over the rest, and a preset follows its upstream:
///
/// * QoS: zenoh's node that offers no per-priority conduits ignores a Join that does
///   (`io/zenoh-transport/src/multicast/rx.rs` @
///   `if !self.manager.config.multicast.is_qos && join.ext_qos.is_some() {`); zenoh-pico has no
///   such rule.
/// * A known member's Join: zenoh-pico takes its next sequence numbers and its lease from it
///   (`src/transport/multicast/rx.c` @ `_z_conduit_sn_list_copy(&entry->_sn_rx_sns, &msg->_next_sn);`);
///   zenoh takes nothing, and reads its id, role, lease and QoS offer against the Join that
///   admitted the member, its batch size apart. Of these another id says that another node holds
///   the address, whose node is admitted where the member is let go.
/// * Which changed terms a known member can no longer be read by: zenoh-pico's, its resolutions
///   and batch size (`src/transport/multicast/rx.c` @
///   `(msg->_batch_size != Z_BATCH_MULTICAST_SIZE)) {`); zenoh's, its version, id, role,
///   resolution, lease and QoS offer (`io/zenoh-transport/src/multicast/rx.rs` @
///   `TransportBody::Join(join) => self.handle_join_from_peer(join, peer)?,`). What becomes of
///   such a member is the group's `known-peer-mismatch`, apart from the rule.
/// * Keep-alive: zenoh-pico's group sends a KeepAlive in each keep-alive tick it sent nothing in
///   ([`MulticastParams::keep_alive`]); zenoh's sends only its JOINs.
pub use crate::policy::GroupJoinRule;

impl MulticastParams {
    /// Whose rule the group judges its members' Joins by: its snapshot's `group-join-rule`. A
    /// build whose domain holds one rule decides it when it is compiled, so the code of the other
    /// rule is not in that build.
    pub const fn join_rule(&self) -> GroupJoinRule {
        self.policy.group_join_rule()
    }

    /// How the group keeps itself alive between its JOINs, as its preset's upstream does:
    /// zenoh-pico's group sends a KeepAlive in each keep-alive tick it sent nothing in, a tick the
    /// least lease of the group (its own and its members') divided by the factor its build states
    /// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
    /// `return _z_fut_fn_result_wake_up_after(min_lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR);`), the
    /// factor a pico session's link divides its lease by (`PICO_KEEPALIVES_PER_LEASE`). zenoh's
    /// group sends only its JOINs (`io/zenoh-transport/src/multicast/link.rs` @
    /// `_ = join(last_join, config.join_interval) => {`): `None`.
    pub fn keep_alive(&self) -> Option<crate::session_init_params::KeepAliveConf> {
        match self.join_rule() {
            GroupJoinRule::Zenoh => None,
            GroupJoinRule::Pico => Some(crate::session_init_params::KeepAliveConf::pico(
                u32::try_from(self.limits.pico_keepalives_per_lease()).unwrap_or(u32::MAX),
            )),
        }
    }

    /// [`Self::keep_alive`] of a group whose endpoint states how many keepalives it sends in a
    /// lease (`link-times`), `per_lease`: that many in the lease its preset divides, the
    /// group's own where its preset sends none.
    #[cfg(all(feature = "link-times", feature = "transport-keepalive"))]
    pub fn keep_alive_of(
        &self,
        per_lease: Option<u32>,
    ) -> Option<crate::session_init_params::KeepAliveConf> {
        use crate::session_init_params::KeepAliveConf;
        match (per_lease, self.join_rule()) {
            (None, _) => self.keep_alive(),
            (Some(per_lease), GroupJoinRule::Zenoh) => Some(KeepAliveConf::zenoh(per_lease)),
            (Some(per_lease), GroupJoinRule::Pico) => Some(KeepAliveConf::pico(per_lease)),
        }
    }

    /// What a batch of a compressing group gives to its `BatchHeader`: counted inside the
    /// group's batch size, as upstream writes the header into the same mtu-sized buffer
    /// (`io/zenoh-transport/src/common/batch.rs` @ `let _ = writer.write_u8(h.as_u8());`).
    pub const BATCH_HEADER_BYTES: usize = 1;

    /// The bytes of the batch this group sends over a link whose datagram carries `datagram`
    /// bytes: the group's own, or the datagram's where it carries less, as zenoh-pico sizes a
    /// group's write buffer (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
    /// `uint16_t mtu = (zl->_mtu < Z_BATCH_MULTICAST_SIZE) ? zl->_mtu : Z_BATCH_MULTICAST_SIZE;`).
    /// The group's JOIN states [`Self::batch_size`] either way: it is what the members agree on,
    /// and bounds what each reads.
    pub fn batch_on(&self, datagram: u16) -> u16 {
        self.batch_size.min(datagram)
    }

    /// The bytes of a message batch this group's frames may fill over a link whose datagram
    /// carries `datagram` bytes: [`Self::batch_on`] less the `BatchHeader` when the group
    /// compresses, so that a frame whose batch just fits is not sent one byte over the budget the
    /// peers read it against.
    pub fn frame_budget(&self, datagram: u16) -> usize {
        let header = if self.compression {
            Self::BATCH_HEADER_BYTES
        } else {
            0
        };
        usize::from(self.batch_on(datagram)).saturating_sub(header)
    }

    /// `datagram`, a transport message no frame carries (the JOIN, the Close), as this group sends
    /// it: in a batch of its own, the `BatchHeader` in front, where the group compresses, as
    /// upstream's group link writes every transport message through a batch
    /// (`io/zenoh-transport/src/multicast/link.rs` @ `let mut batch = WBatch::new(self.inner.config.batch);`),
    /// and as it is written otherwise. A member of a compressing group drops a datagram without
    /// the header.
    #[cfg(feature = "alloc")]
    pub fn unframed_datagram(&self, datagram: alloc::vec::Vec<u8>) -> alloc::vec::Vec<u8> {
        #[cfg(feature = "transport-compression")]
        if self.compression {
            return crate::compression::compress_batch(&datagram);
        }
        datagram
    }

    /// The sequence-number resolution this node's Join states: the group's own, or the protocol
    /// default under `join-sn-resolution` = `default`, whatever the group runs at.
    pub const fn join_seq_num_res(&self) -> u8 {
        match self.policy.join_sn_resolution() {
            crate::policy::JoinSnResolution::Own => self.seq_num_res,
            crate::policy::JoinSnResolution::Default => PROTOCOL_DEFAULT_RESOLUTION,
        }
    }

    /// R311kq — whether this node's JOIN must carry the S-flag optionals
    /// (`sn_res` cbyte + `batch_size`): exactly when any of them departs
    /// from the protocol defaults, so an omitted optional stays an honest
    /// "I run the protocol defaults" statement (zenoh-pico
    /// `_z_t_msg_make_join`, protocol/definitions/transport.c:117-120).
    pub fn join_advertises_caps(&self) -> bool {
        self.join_seq_num_res() != PROTOCOL_DEFAULT_RESOLUTION
            || self.req_id_res != PROTOCOL_DEFAULT_RESOLUTION
            || self.batch_size != PROTOCOL_DEFAULT_BATCH_SIZE
    }
}

impl MulticastParams {
    /// These parameters under `rule`, or `None` where the build's domain of `group-join-rule`
    /// leaves it out: a group whose other terms are one preset's and whose rule is another's.
    pub fn under_rule(mut self, rule: GroupJoinRule) -> Option<Self> {
        self.policy.select_group_join_rule(rule).ok()?;
        Some(self)
    }
}

/// R311ls/R311lt — the static parameterization of one multicast drive-loop
/// run, separated from the loop's live collaborators (dispatcher / link /
/// clock handles, the observer callback, the I/O seam) via the
/// Introduce-Parameter-Object refactor. Shared by BOTH transport profiles'
/// drive loops — the AP `wz_runtime_tokio::multicast_glue::drive_multicast_session`
/// and the MCU `wz_session_lwip::multicast_drive::run_multicast_session` — so
/// the "what configures the loop" inputs have one SSOT and each entry point
/// stays within clippy's argument-count bound (the multicast loops are large
/// enough to trip it). The `params` borrow lives for the call's duration; the
/// two scalars are owned.
pub struct MulticastDriveConfig<'a> {
    /// The multicast protocol config (zid, lease, batch_size, JOIN interval,
    /// SN / req-id resolutions) the loop advertises in its JOIN beacon and
    /// enforces on inbound peers.
    pub params: &'a MulticastParams,
    /// Scheduler cadence: a loop that sweeps on a tick falls to a PeerSweep tick
    /// every `tick_ms` (>= the §3.1 lease/3 cadence; sweeping more often only
    /// sharpens eviction, and sweep is idempotent). The MCU pump judges its
    /// members' leases at their due instead, and offers a datagram the socket
    /// held back again a `tick_ms` after its last step.
    pub tick_ms: u64,
    /// Bounded select-loop / poll-loop budget for tests (`Some(n)`);
    /// production passes `None` to run until the link is lost.
    pub max_iters: Option<usize>,
}

/// R311lt — outcome of one multicast drive-loop run, shared by the AP
/// (`drive_multicast_session`) and MCU (`run_multicast_session`) loops so the
/// two profiles report the same terminal vocabulary.
///
/// R2390 — and BOTH profiles now reach all three. This paragraph used to say
/// "The MCU poll loop never produces [`Self::LinkLost`] (its `try_recv` has no
/// link-loss event — a silent group is just an empty poll), so that variant is
/// AP-only in practice". Its premise survives and its conclusion does not: a
/// `try_recv` still cannot tell a quiet group from a dead interface, which is
/// why the MCU answer is not the RX path but the CARRIER the lwIP port already
/// maintains. The shared vocabulary is therefore no longer shared-in-name for
/// one of its three words.
///
/// ⚠ Two docs carried that claim and only one of them is where a reader looks:
/// this paragraph and the variant's own. R2390 struck both in the same edit,
/// because a fossil quoted twice is the shape that outlives the round that
/// thinks it removed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MulticastOutcome {
    /// The session left Running (e.g. a pre-stopped dispatcher).
    Stopped,
    /// The multicast link was lost: the AP loop's `select!` `LinkEvent::Lost`
    /// arm, and — since R2390 — the MCU loop's per-iteration carrier read
    /// (`LwipLink::any_link_is_up`, the lwIP `NETIF_FLAG_LINK_UP` bit a port's
    /// PHY driver writes). Both drive `notify_link_lost` before returning, so
    /// the peer table is cleared on either. This doc said "AP only — the MCU
    /// poll loop has no equivalent event" until that round.
    LinkLost(crate::link::LostCause),
    /// The bounded iteration budget was exhausted (test guard).
    IterationLimit,
}

impl MulticastOutcome {
    /// Whether this terminal is one a group face should RE-JOIN after.
    ///
    /// R2560 — this judgement lives beside the type it interrogates, and that
    /// placement is the whole point. R2376 built the same decision inside
    /// `wz-runtime-tokio`'s `GroupRejoin`, whose own doc gives the reason it
    /// exists: the two AP spawners differ in what they drive, so "what is
    /// genuinely common is the DECISION: is this outcome worth re-joining for,
    /// and how long should the face wait first", kept in one place "so the two
    /// loops cannot drift on the part that carries the reasoning".
    ///
    /// ⚠ THAT ARGUMENT WAS RIGHT AND ITS PLACEMENT COULD NOT DELIVER IT. The
    /// decision sat in a crate `wz-session-lwip` does not depend on, so the MCU
    /// profile could not reach it at all — while PRODUCING the very type it
    /// judges, since [`MulticastOutcome`] lives here and both profiles return
    /// it. A judgement about a shared type, parked where only one of its two
    /// producers can see it, does not prevent drift; it guarantees that the
    /// second producer must either re-derive it or go without. The MCU loop
    /// went without: since R2390 it DETECTS the carrier drop and returns
    /// [`Self::LinkLost`], and nothing re-joins.
    ///
    /// The pacing deliberately does NOT move here. How long to wait is a
    /// runtime question — a tokio sleep against a coop busy-poll — and the
    /// schedule type also serves the reconnect supervisor and the router
    /// re-dial, neither of which is multicast. Only the part that is a property
    /// of THIS enum belongs with it.
    ///
    /// `LinkLost` alone, and the match is exhaustive on purpose: a fourth
    /// terminal added later cannot compile until someone decides which side it
    /// falls on. [`Self::Stopped`] is the host's own signal (pico's reopen task
    /// exits the same way, on an emptied session config) and
    /// [`Self::IterationLimit`] is the test guard production never arms —
    /// re-joining on either would turn a graceful stop into an unstoppable
    /// face.
    pub fn warrants_rejoin(&self) -> bool {
        match self {
            Self::LinkLost(_) => true,
            Self::Stopped | Self::IterationLimit => false,
        }
    }
}

#[cfg(test)]
mod rejoin_judgement_tests {
    use super::*;

    /// R2560 — the judgement over the WHOLE terminal vocabulary, asserted as a
    /// set rather than one arm at a time.
    ///
    /// A test naming only `LinkLost` would pass on a predicate that answered
    /// `true` for everything, which is the failure this decision exists to
    /// prevent: re-joining on [`MulticastOutcome::Stopped`] turns a graceful
    /// stop into a face the host cannot put down. So both directions are
    /// pinned, and the negative arm is the load-bearing one.
    ///
    /// ⚠ WHAT PINS THE POPULATION IS NOT THIS TEST — it is the exhaustive
    /// `match` in the function, which refuses to compile when a fourth terminal
    /// is added. That is a stronger guard than any list here could be, because
    /// a list would go stale silently while the compiler cannot.
    #[test]
    fn only_a_lost_link_warrants_a_rejoin() {
        assert!(
            MulticastOutcome::LinkLost(crate::link::LostCause::OsError(0)).warrants_rejoin(),
            "a dropped carrier is the outage this decision exists for"
        );
        assert!(
            !MulticastOutcome::Stopped.warrants_rejoin(),
            "the host's own stop must not be re-joined, or the face cannot be put down"
        );
        assert!(
            !MulticastOutcome::IterationLimit.warrants_rejoin(),
            "the test guard is not an outage; production never arms it"
        );
    }
}
