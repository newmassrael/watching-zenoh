// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ej — per-deploy session handshake parameters lifted from
//! `wz-runtime-tokio::session_glue`.
//!
//! `SessionInitParams` is the bundle of codec field values that drive
//! the 4-way handshake + close (version / whatami / zid / resolutions /
//! batch size / lease / cookie + signing key). It is a pure owned value
//! type — alloc-gated (it holds a `Vec<u8>` cookie and a
//! [`crate::signing_key::SigningKey`]) with no codec / async / tokio
//! coupling, so it belongs on the runtime-agnostic side: an MCU profile
//! drives the session FSM with the same typed params as the tokio AP
//! profile. This move was unblocked by R311ei lifting `SigningKey` into
//! this crate (the field's type now resolves here). `session_glue.rs`
//! keeps a `pub use` re-export so the `crate::session_glue::SessionInitParams`
//! callsites (the `SessionLinkActions::params` field, `session.rs`,
//! `wz-ap-demo`, and the `fixture_session_init_params` test-support
//! builder) resolve unchanged. A DP3 leaf out of `session_glue.rs`.

#[cfg(not(feature = "session-fixed-storage"))]
use alloc::vec::Vec;

use wz_codecs::whatami::WhatAmI;

use crate::limits::SessionLimits;
use crate::policy::{SessionPolicy, SnResolution};
use crate::session_settings::SettingsHold;
use crate::signing_key::SigningKey;

pub use crate::session_zid::{SessionZid, ZidError, ZID_MAX};

/// The longest cookie a session keeps on the `session-slot` profile, in bytes: the build's
/// `HANDSHAKE_COOKIE_BYTES` limit, 176 unless it says otherwise. It is the node's own bound and not
/// the codec's: the INIT body declares a cookie of up to [`COOKIE_FIELD_MAX`] (`sce:max-size` of the
/// generated `InitBody`) and the OPEN body declares none, so a cookie the decoder accepts may be
/// longer than this: the in-place read refuses it (`inbound::read_control`), and the fixed form
/// keeps none (see [`session_bytes`]). The growable profile keeps any length and does not read it.
pub const COOKIE_MAX: usize = crate::caps::HANDSHAKE_COOKIE_BYTES;

/// The capacity the generated `InitBody` declares for its cookie field
/// (`sce:max-size="65535"` in sources/codecs/init_body.scxml): the most [`COOKIE_MAX`] may be, since
/// the cookie an INIT acknowledgement delivers is the one an OPEN echoes. The OPEN body's own cookie
/// field has no bound (its source says so: upstream reads it with the length of a slice).
pub const COOKIE_FIELD_MAX: usize = 65535;

// The cookie bound is refused when the build is made, not when a handshake meets a cookie that does
// not fit: above the INIT field's capacity it buys nothing, and below the widest cookie this node
// issues itself a fixed-memory acceptor could not keep the cookie its own peer echoes, so no session
// it accepted would be admitted.
const _: () = assert!(
    COOKIE_MAX >= 1 && COOKIE_MAX <= COOKIE_FIELD_MAX,
    "HANDSHAKE_COOKIE_BYTES is in 1..=65535, the INIT cookie field's capacity"
);
#[cfg(all(
    feature = "session-fixed-storage",
    feature = "session-unicast-accept",
    feature = "accept-cookie"
))]
const _: () = assert!(
    COOKIE_MAX >= crate::accept_cookie::ACCEPT_COOKIE_MAX_BYTES,
    "HANDSHAKE_COOKIE_BYTES is at least the widest cookie an accepting node issues"
);

/// Bytes a session keeps for the length of one handshake: a zid, a cookie.
///
/// A growable vector on the heap profile. An array of `N` bytes held in the session's own
/// storage, where a value that does not fit is refused rather than grown into, where the session's
/// storage is fixed at its open (`session-fixed-storage`, which `session-slot` and the C
/// library's cooperative presets turn on): a session there holds no handshake byte on the heap.
#[cfg(not(feature = "session-fixed-storage"))]
pub type SessionBytes<const N: usize> = Vec<u8>;

/// Whether this build's sessions keep their storage fixed at the open
/// (`session-fixed-storage`): a session there grows nothing on the heap after its open.
///
/// A constant and not only a `cfg`, as [`crate::driver_loop::RX_LENT_ONLY`] is, so a crate that
/// counts what a session allocates after its open holds the fixed form to none and reads the
/// growable form's count as what it is.
pub const SESSION_FIXED_STORAGE: bool = cfg!(feature = "session-fixed-storage");
/// See the growable form of this alias.
#[cfg(feature = "session-fixed-storage")]
pub type SessionBytes<const N: usize> = heapless::Vec<u8, N>;

/// Copy `src` into session bytes, or `None` when `N` cannot hold it (which only
/// the fixed form can say: the growable one always fits).
pub fn session_bytes<const N: usize>(src: &[u8]) -> Option<SessionBytes<N>> {
    #[cfg(not(feature = "session-fixed-storage"))]
    {
        Some(src.to_vec())
    }
    #[cfg(feature = "session-fixed-storage")]
    {
        let mut bytes = heapless::Vec::new();
        crate::bounded::push_bytes(&mut bytes, src).ok()?;
        Some(bytes)
    }
}

/// The storage [`SessionBytes`] is on this build, refilled where it lies.
///
/// [`store_session_bytes`] is generic over this storage and not over a capacity: the growable
/// form of [`SessionBytes`] names no capacity, so a capacity parameter could not be inferred from
/// a slot of that form and every caller would have to spell it out.
pub trait SessionBytesStore: Default {
    /// Whether this storage holds a value of `len` bytes: the rule [`Self::refill`] keeps by,
    /// which only the fixed form can answer `false`.
    fn holds(len: usize) -> bool;

    /// Hold `src` in place of what was held: `false` when it does not fit, which only the fixed
    /// form can say.
    fn refill(&mut self, src: &[u8]) -> bool;
}

#[cfg(not(feature = "session-fixed-storage"))]
impl SessionBytesStore for Vec<u8> {
    fn holds(_len: usize) -> bool {
        true
    }

    fn refill(&mut self, src: &[u8]) -> bool {
        self.clear();
        self.extend_from_slice(src);
        true
    }
}

#[cfg(feature = "session-fixed-storage")]
impl<const N: usize> SessionBytesStore for heapless::Vec<u8, N> {
    fn holds(len: usize) -> bool {
        crate::bounded::append_end::<N>(0, len).is_some()
    }

    fn refill(&mut self, src: &[u8]) -> bool {
        self.clear();
        crate::bounded::push_bytes(self, src).is_ok()
    }
}

/// [`session_bytes`] written into `slot` where it lies: `slot` holds a copy of `src` after, or
/// `None` when its storage cannot hold it. A slot of the fixed form is as wide as its capacity,
/// and a value built beside it and moved in was one more such copy in the frame of every caller.
pub fn store_session_bytes<B: SessionBytesStore>(slot: &mut Option<B>, src: &[u8]) {
    if !slot.get_or_insert_with(B::default).refill(src) {
        *slot = None;
    }
}

/// Whether a session keeps a handshake cookie of `len` bytes, by the rule its cookie storage
/// ([`SessionBytes`] of [`COOKIE_MAX`]) keeps by: the read that refuses a cookie the session
/// would not keep (`inbound::read_control`) and the store that keeps it judge by one rule.
pub fn keeps_cookie(len: usize) -> bool {
    <SessionBytes<COOKIE_MAX> as SessionBytesStore>::holds(len)
}

/// A cookie for [`SessionInitParams::cookie`] from an array the caller wrote, written the
/// same way on every profile. An array longer than [`COOKIE_MAX`] does not build; a cookie
/// read at run time is copied with [`session_bytes`], whose refusal the caller reports.
pub fn cookie_bytes<const N: usize>(src: [u8; N]) -> SessionBytes<COOKIE_MAX> {
    const {
        assert!(
            N <= COOKIE_MAX,
            "a cookie the node sets is at most COOKIE_MAX bytes"
        );
    }
    // The assertion above holds the array to the capacity, so the copy always has room.
    session_bytes::<COOKIE_MAX>(&src).unwrap_or_default()
}

/// Per-deploy parameters that drive the codec field values for the
/// 4-way handshake + close. Production callers source these from
/// `deploy.yaml`; tests pass fixed values for reproducible wire bytes.
///
/// # No protocol version here
///
/// The version an Init announces is the protocol's
/// ([`wz_codecs::wire_const::PROTOCOL_VERSION`]), and the encoder writes it
/// without asking. Upstream holds it the same way: its transport manager's
/// version is set to `zenoh_protocol::VERSION` and no builder method moves it.
/// A field here let tests announce a version no zenoh speaks, and once an
/// acceptor refuses a foreign version that is a node that cannot be dialled.
///
/// # Its settings
///
/// The policies and the limits are values where a caller makes the bundle, and what the session's
/// runtime holds them by where a link's kernel keeps it ([`KernelInit`]): a link lent its
/// session's reads them where the session has them.
/// Laid out as declared (`repr(C)`), what a send reads of a session that is up first (`peer_row`, "Lines").
#[derive(Debug, Clone)]
#[repr(C)]
pub struct SessionInitParams<P = SessionPolicy, M = SessionLimits> {
    /// The value of every policy this session's machines read: the snapshot its creator resolved
    /// for it, starting from [`SessionPolicy::defaults`]. A machine of the session reads a policy
    /// here and never from the build. It rides here for the reason [`Self::tx_queue`] does; the
    /// queue's own policy values ([`TxQueueConf::of_snapshot`]) are derived from the same
    /// snapshot by the creator.
    pub policy: P,
    /// The value of every limit this session's tables are held to: the snapshot its creator
    /// resolved for it, starting from [`SessionLimits::defaults`]. A table of the session reads its
    /// bound here and never from the build. It rides here for the reason [`Self::tx_queue`] does.
    /// Where the build allows each limit one value the snapshot holds no byte, and a field of no
    /// size adds no padding to the bundle: its alignment is a `usize`'s, under the `u64` fields'.
    pub limits: M,
    /// Per-link batch size (bytes). Transport.h documents 1..=65535.
    /// `0` is wz's INTERNAL "unset" sentinel — it must never reach the
    /// wire; every advertisement / comparison reads
    /// [`Self::effective_batch_size`] (R311kj).
    pub batch_size: u16,
    /// This node's role (Router / Peer / Client). The handshake encoder
    /// projects it to the 2-bit INIT / OPEN cbyte wire form via
    /// [`WhatAmI::to_wire`] (`_z_whatami_to_uint8`, transport.c:31-37) at
    /// the codec edge — the typed role is stored, not a pre-encoded byte,
    /// so the API-vs-wire form is no longer ambiguous across call sites.
    pub whatami: WhatAmI,
    /// The width of the sequence numbers the session offers in its Init, a value of the
    /// `sn-resolution` policy; the Init carries its two-bit code ([`SnResolution::wire_code`]).
    pub seq_num_res: SnResolution,
    /// Request-id resolution (0..=3).
    pub req_id_res: u8,
    /// R2924 — the session's outbound queue configuration: upstream's
    /// `transport/link/tx/queue` sizes and congestion waits. Not a codec
    /// value, unlike the Init's fields; it rides here because this bundle is
    /// the one per-session carrier every open path — dial, accept, reconnect,
    /// the C ABI and the MCU acceptor — already hands to the session.
    pub tx_queue: TxQueueConf,
    /// How often the session's keepalive speaks for it on an idle link: a
    /// share of a lease, upstream's `transport/link/tx/keep_alive` and
    /// zenoh-pico's `Z_TRANSPORT_LEASE_EXPIRE_FACTOR`. See [`KeepAliveConf`].
    pub keep_alive: KeepAliveConf,
    /// The session's inbound link configuration: upstream's
    /// `transport/link/rx` block as far as a session acts on it. It rides here
    /// for the reason [`Self::tx_queue`] does.
    pub link_rx: LinkRxConf,
    /// Lease duration in milliseconds — ALWAYS milliseconds on both
    /// sides (R311ku; the pre-ku shape was a raw wire value plus a
    /// `lease_in_seconds` unit flag every consumer had to project).
    /// The OPEN encoder derives the `_Z_FLAG_T_OPEN_T` wire form itself
    /// (`crate::lease::lease_to_wire`): a whole-second value rides the
    /// wire compacted to seconds under T=1, exactly like zenoh-pico's
    /// `_z_t_msg_make_open_syn/_ack` (definitions/transport.c:196-214).
    pub lease_ms: u64,
    /// Initial sequence number for the reliable channel (VLE-encoded
    /// inside the open body).
    pub initial_sn: u64,
    /// The region this node names itself, announced by every Init the session sends as its
    /// last extension (`0x8`, the largest id an Init carries), and by none when `None`. Part of
    /// what the session is opened with and never changed after: upstream builds its
    /// `RegionNameFsm` once from the configuration and returns the name from both
    /// `send_init_syn` and `send_init_ack`
    /// (`io/zenoh-transport/src/unicast/establishment/ext/region_name.rs` @ `fn send_init_syn`).
    pub region: Option<crate::extregion::RegionName>,
    /// Cookie material exchanged on the InitAck → OpenSyn echo path.
    ///
    /// On the Initiator side this is the bytes received in the
    /// peer's InitAck; the Initiator re-emits them verbatim in the
    /// OpenSyn frame so the peer can MAC-verify ownership of the
    /// session start.
    ///
    /// On the Accepting side this field is only the FALLBACK: the live
    /// mint is `generate_cookie_hmac_sha256(cookie_signing_key, peer_zid,
    /// cookie_nonce)` per RFC §5.M, and it is what an initiator's echo is
    /// checked against. R311y813 made the per-handshake nonce a required
    /// input, so an acceptor's emitted cookie is NOT reproducible from this
    /// bundle alone — a test that wants to predict it reads the nonce off
    /// `SessionLinkActions::cookie_nonce` (a code span, not a link: the
    /// accessor shares its name with the slot it reads). This
    /// field reaches the wire only where no peer zid or no nonce is known,
    /// and in that state `cookie_valid` admits nothing.
    pub cookie: SessionBytes<COOKIE_MAX>,
    /// ZenohID, one to sixteen bytes by its type, so a session is refused an
    /// invalid zid where its parameters are made and never later. The codec
    /// encodes the length in the high 4 bits of `cbyte` as `zid_len - 1`.
    pub zid: SessionZid,
    /// Per-process secret key used by the Accepting side to MAC the
    /// outbound cookie, held only where the session machine has that role
    /// ([`CookieKey`]). Made from a [`SigningKey`], so length validation
    /// (>= 32 bytes per RFC §5.M) + drop-time zeroize are enforced by that
    /// type. Initiator side does not consume this field; the cookie value
    /// flows inbound from the peer's InitAck instead.
    pub cookie_signing_key: CookieKey,
}

/// The bundle as the kernel of a link of a runtime `R` keeps it, its settings held as `R` holds
/// them ([`SettingsHold`]).
pub type KernelInit<R> = SessionInitParams<
    <<R as crate::link::SessionRuntime>::Settings as SettingsHold>::Policy,
    <<R as crate::link::SessionRuntime>::Settings as SettingsHold>::Limits,
>;

/// The bundle of a link that reads its session's settings where the session keeps them
/// ([`LentSettings`](crate::session_settings::LentSettings)).
pub type LentInitParams =
    SessionInitParams<crate::session_settings::LentPolicy, crate::session_settings::LentLimits>;

/// Upstream's default `transport/link/rx/max_message_size`, 1 GiB
/// (`commons/zenoh-config/src/defaults.rs` @ `max_message_size: 2_usize.pow(30),`).
pub const RX_MAX_MESSAGE_SIZE: usize = 1 << 30;

/// A session's inbound link configuration: upstream's `transport/link/rx`
/// section as far as a session acts on it.
///
/// `max_message_size` is the largest message the session rejoins from
/// fragments, in bytes. The rule is upstream's: a fragment whose bytes would
/// take the chain past it ends the chain
/// (`io/zenoh-transport/src/common/defragmentation.rs` @
/// `if new_len > self.capacity {`). A message that arrives whole in one frame
/// is never measured against it, so `0` rejoins no chain and still delivers
/// every unfragmented message.
///
/// The reassembly pool a host is built with is a second bound beside this one,
/// and the smaller of the two is what holds: a value above the pool's slot can
/// only be read as the slot.
///
/// `buffer_size` is the read storage each stream link pools, in bytes: the
/// link keeps `buffer_size / mtu` buffers of one frame each, and at least one,
/// as upstream's RX task does
/// (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `let mut n = rx_buffer_size / mtu;`).
/// A frame read while every pooled buffer is still held gets storage of its
/// own, so the value bounds what is reused and never what is received.
///
/// `tcp_mtu` is how a link over a TCP connection (TCP, and TLS over it) sizes
/// its MTU, the largest batch it reads and the one it sends: the session
/// advertises no larger a batch, divides `buffer_size` by the smaller of it
/// and the negotiated batch, and fragments to it. It is not a key of the
/// document; the ABI states it, zenoh's rule for the zenoh-c ABI and the Rust
/// API, zenoh-pico's for the pico ABI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRxConf {
    /// `transport/link/rx/buffer_size`, in bytes.
    pub buffer_size: usize,
    /// `transport/link/rx/max_message_size`, in bytes.
    pub max_message_size: usize,
    /// How a link over a TCP connection sizes its MTU.
    pub tcp_mtu: TcpLinkMtu,
    /// Whether the session reads the peer's region name off its Init and its
    /// remote bound off its Open, and decides a bound of its own to announce,
    /// in a build with `handshake-regions`. `true` is zenoh's, whose handshake
    /// carries both (`io/zenoh-transport/src/unicast/establishment/ext/region_name.rs` @
    /// `pub(crate) fn other_region_name`);
    /// `false` is zenoh-pico's, whose transport has neither: the two entries are
    /// passed over as unread, so a malformed one refuses nothing, and no bound is
    /// announced. The pico ABI states the session's policy of the same name.
    pub handshake_regions: bool,
    /// The rules the session judges its peers' extension chains by beyond the reading zenoh-pico's
    /// reader also does ([`ChainRules`](crate::ext_admit::ChainRules)). The default is the
    /// build's ([`ChainRules::BUILD`](crate::ext_admit::ChainRules::BUILD)): zenoh's, which
    /// refuses as well what zenoh 1.10.2 refuses of a chain, in a build with `ext-body-rules`.
    /// The pico ABI states the session's policy of the same name
    /// ([`ChainRules::under`](crate::ext_admit::ChainRules::under)).
    pub chain_rules: crate::ext_admit::ChainRules,
}

/// Upstream's default `transport/link/rx/buffer_size`, one batch of the
/// widest size (`commons/zenoh-config/src/defaults.rs` @ `buffer_size: BatchSize::MAX as usize,`).
pub const RX_BUFFER_SIZE: usize = u16::MAX as usize;

impl LinkRxConf {
    /// The receive pool of a link whose negotiated batch is `batch_bytes`: `buffer_size` over the
    /// batch, at least one buffer, a batch of no bytes counted as one buffer
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let mut n = rx_buffer_size / mtu;`).
    pub const fn pool_shape(&self, batch_bytes: usize) -> crate::link::RxPoolShape {
        let buffers = match self.buffer_size.checked_div(batch_bytes) {
            Some(0) | None => 1,
            Some(buffers) => buffers,
        };
        crate::link::RxPoolShape {
            buffers,
            batch_bytes,
        }
    }
}

impl Default for LinkRxConf {
    fn default() -> Self {
        Self {
            buffer_size: RX_BUFFER_SIZE,
            max_message_size: RX_MAX_MESSAGE_SIZE,
            tcp_mtu: TcpLinkMtu::BUILD,
            handshake_regions: true,
            chain_rules: crate::ext_admit::ChainRules::BUILD,
        }
    }
}

/// How a link over a TCP connection sizes its MTU: the two rules wz's presets
/// differ by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcpLinkMtu {
    /// zenoh's: the widest batch less the IP header of the connection's local
    /// address (40 bytes for IPv4, 60 for IPv6), and on unix down to the
    /// largest multiple of half the connection's MSS below that
    /// (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
    /// `let mss = socket.mss().unwrap_or(mtu as u32) / 2;`; the TLS link reads
    /// the same of its TCP socket). A number of the host and the connection:
    /// on a Linux loopback the accepting socket reads an MSS of 32,768 before
    /// any data, which gives 49,152. In a build that carries it alone
    /// (`tcp-mss-batch`).
    #[cfg(feature = "tcp-mss-batch")]
    HalfMssMultiple,
    /// zenoh-pico's: the widest batch, whatever the connection
    /// (`vendor/zenoh-pico/src/link/unicast/tcp.c` @ `// Maximum MTU for TCP`).
    Widest,
}

/// What a TCP connection's MSS read gave, for `TcpLinkMtu::mtu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcpMss {
    /// The read gave this many bytes.
    Read(u32),
    /// The platform reads one and the read failed: zenoh then takes the MTU
    /// before the MSS is applied as the MSS.
    Failed,
    /// The platform reads none (zenoh reads it on unix only), so the MTU stays
    /// at the header rule.
    Unread,
}

/// The TCP connection a link runs over, as the link read it when it was made:
/// what `TcpLinkMtu::mtu` sizes the link's batch by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpConnection {
    /// Whether the connection's local address is IPv6.
    pub v6: bool,
    /// What the read of the connection's MSS gave.
    pub mss: TcpMss,
}

impl TcpLinkMtu {
    /// Whether the build carries a rule that reads the connection. A build that
    /// carries none asks no link for it, so a stack of sockets need not be able
    /// to answer.
    pub const READS_CONNECTION: bool = cfg!(feature = "tcp-mss-batch");

    /// The rule a session keeps whose ABI states none: zenoh's where the build
    /// carries it, else zenoh-pico's.
    pub const BUILD: Self = {
        #[cfg(feature = "tcp-mss-batch")]
        {
            Self::HalfMssMultiple
        }
        #[cfg(not(feature = "tcp-mss-batch"))]
        {
            Self::Widest
        }
    };

    /// The MTU of a connection whose local address is IPv6 when `v6`, and
    /// whose MSS read gave `mss`.
    ///
    /// One divergence: an MSS of 0 or 1 halves to 0, on which zenoh's search
    /// for the multiple never ends; here it leaves the MTU at the header rule.
    #[cfg(feature = "tcp-mss-batch")]
    pub fn mtu(self, v6: bool, mss: TcpMss) -> usize {
        const WIDEST: u32 = u16::MAX as u32;
        match self {
            Self::Widest => WIDEST as usize,
            Self::HalfMssMultiple => {
                // The IP and TCP headers the widest segment leaves room for: no underflow.
                let mtu = WIDEST.saturating_sub(if v6 { 60 } else { 40 });
                let half = match mss {
                    TcpMss::Read(mss) => mss / 2,
                    TcpMss::Failed => mtu / 2,
                    TcpMss::Unread => return mtu as usize,
                };
                // The largest multiple of the half below the MTU, the one zenoh's search adds
                // its way to, found with no search: a session reads it on every batch it
                // decompresses. A half of the MTU or more, or of nothing, leaves the MTU.
                if half >= mtu {
                    return mtu as usize;
                }
                mtu.saturating_sub(1)
                    .checked_div(half)
                    .map_or(mtu, |times| half.saturating_mul(times)) as usize
            }
        }
    }
}

/// Upstream's default `transport/link/tx/keep_alive`, keepalives in one lease
/// (`commons/zenoh-config/src/defaults.rs` @ `keep_alive: 4,`).
pub const KEEP_ALIVE_PER_LEASE: u32 = 4;

/// zenoh-pico's default `Z_TRANSPORT_LEASE_EXPIRE_FACTOR`
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @
/// `set(Z_TRANSPORT_LEASE_EXPIRE_FACTOR 3 CACHE STRING "Default session lease expire factor.")`).
pub const PICO_LEASE_EXPIRE_FACTOR: u32 = 3;

/// How often a session's keepalive speaks on an idle link: the lease the peer may let this end
/// go after, divided by `per_lease`.
///
/// It is the transmit side of liveness. The peer closes a session it has heard
/// nothing from for its lease, so a session that sends nothing else sends a
/// keepalive whenever it has been silent for one interval, and the peer hears
/// about `per_lease` of them in each lease. Upstream configures it as
/// `transport/link/tx/keep_alive` (4 by default) and zenoh-pico builds it in as
/// `Z_TRANSPORT_LEASE_EXPIRE_FACTOR` (3 by default), which is `Default`.
///
/// The lease divided is the smaller of the two the link's ends said
/// (`SessionLinkActions::keepalive_interval_ms`), under either count. zenoh divides its own
/// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
/// `let keep_alive = self.manager.config.unicast.lease`), which a zenoh-pico peer of a shorter
/// lease lets go of: it holds the link for the smaller
/// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `param->_lease = (oam._body._open._lease < Z_TRANSPORT_LEASE) ? oam._body._open._lease : Z_TRANSPORT_LEASE;`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAliveConf {
    /// Keepalives in one lease; at least 1 (a config stating 0 is refused
    /// before it reaches a session, as upstream's division by it would fail).
    pub per_lease: u32,
}

impl Default for KeepAliveConf {
    fn default() -> Self {
        Self::PICO
    }
}

impl KeepAliveConf {
    /// zenoh-pico's keepalive at its default factor.
    pub const PICO: Self = Self::new(PICO_LEASE_EXPIRE_FACTOR);

    /// zenoh's keepalive at its default `transport/link/tx/keep_alive`.
    pub const ZENOH: Self = Self::new(KEEP_ALIVE_PER_LEASE);

    /// `per_lease` keepalives in a lease.
    pub const fn new(per_lease: u32) -> Self {
        Self { per_lease }
    }

    /// What a session whose lease is `lease_ms` leaves a message that may not be dropped to keep its
    /// KeepAlive behind under `pace` ([`crate::lease::lease_left_us`]), its keep-alive dividing
    /// that lease before any peer advertised one: a link's own, once it holds a peer, is
    /// `SessionLinkActions::lease_left_us`.
    pub const fn lease_left_us(&self, lease_ms: u64, pace: crate::policy::KeepAlivePace) -> u64 {
        crate::lease::lease_left_us(lease_ms, self.interval_ms(lease_ms), pace)
    }

    /// The interval, in milliseconds, of a lease of `lease_ms`. Never 0, so a
    /// degenerate lease does not spin the emitter; a `per_lease` of 0 reads as 1.
    pub const fn interval_ms(&self, lease_ms: u64) -> u64 {
        let per_lease = if self.per_lease == 0 {
            1
        } else {
            self.per_lease as u64
        };
        match lease_ms.checked_div(per_lease) {
            Some(0) | None => 1,
            Some(interval) => interval,
        }
    }
}

/// How long a DROPPABLE message waits for room on its conduit's link before it is dropped, in
/// microseconds, where no session is there to state it: the build's
/// ([`crate::caps::WAIT_BEFORE_DROP_US`]), which is upstream's default
/// `transport/link/tx/queue/congestion_control/drop/wait_before_drop` unless the build states another
/// (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,`).
pub const WAIT_BEFORE_DROP_US: u64 = crate::caps::WAIT_BEFORE_DROP_US as u64;

/// How long a BLOCKING message waits for room before the session is closed as unresponsive, in
/// microseconds, where no session is there to state it: the build's
/// ([`crate::caps::WAIT_BEFORE_CLOSE_US`]), which is upstream's default
/// `transport/link/tx/queue/congestion_control/block/wait_before_close` unless the build states
/// another (`commons/zenoh-config/src/defaults.rs` @ `wait_before_close: 5000000,`).
pub const WAIT_BEFORE_CLOSE_US: u64 = crate::caps::WAIT_BEFORE_CLOSE_US as u64;

/// R2924 — a session's outbound queue configuration: upstream's
/// `transport/link/tx/queue` section as far as a session acts on it — the
/// per-priority queue sizes its links' writer queues take at Established
/// ([`crate::link::TxQueueShape`]), and the two congestion waits its senders
/// spend before dropping a message or closing the session.
///
/// Laid out as declared (`repr(C)`), the waits a send reads first (`peer_row`, "Lines").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct TxQueueConf {
    /// The `tx-no-progress-deadline` policy: a second bound on a BLOCKING message, in
    /// microseconds with no fragment of it going out ([`crate::tx_deadline::PushDeadline`]).
    /// The total wait, `wait_before_close_us`, still ends the message, and a fragment out
    /// starts this window again without making the total longer: the message is given up
    /// on at whichever bound comes first. `None`, upstream's behaviour, is the total wait
    /// alone. A window past the total wait is refused ([`Self::validate`]).
    pub no_progress_us: Option<u64>,
    /// `congestion_control/drop/wait_before_drop`, in microseconds.
    pub wait_before_drop_us: u64,
    /// R2926 — `congestion_control/drop/max_wait_before_drop_fragments`, in
    /// microseconds: how far the fragments of a droppable chain may extend
    /// its deadline, all together.
    pub max_wait_before_drop_fragments_us: u64,
    /// `congestion_control/block/wait_before_close`, in microseconds.
    pub wait_before_close_us: u64,
    /// `batching/time_limit`, in microseconds (the key states milliseconds): the longest a link's
    /// writer holds an open batch back while producers keep adding to it
    /// ([`crate::link::TxPipeline::batching_time_limit_us`]). The writer's own bound,
    /// [`crate::link::BATCHING_TIME_LIMIT_US`], when the configuration states none.
    pub batching_time_limit_us: u64,
    /// Batches each priority's queue holds, by `Priority` wire byte.
    pub sizes: [usize; crate::qos::Priority::NUM],
    /// The `tx-expiry-keeps-session` policy: what a blocking message that found no room in
    /// its deadline costs. `false`, upstream's behaviour, closes the session as unresponsive
    /// and tells the sender nothing. `true` drops the message, tells the sender
    /// ([`SendWireError::Expired`](crate::send_wire_error::SendWireError::Expired)), and keeps
    /// the session open, until as many in a row as `TX_EXPIRY_CLOSE_AFTER`
    /// of the session's snapshot ([`SessionInitParams::limits`]) close it after all.
    pub expiry_keeps_session: bool,
    /// `batching/enabled`: whether the session stages its messages into an open frame per
    /// conduit that the link's writer flushes when it falls idle, so that a burst leaves in few
    /// large frames. `false` sends every message as a frame of its own as soon as it is staged,
    /// which is what upstream's pipeline does with batching off: it moves each serialized
    /// batch out at once (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `if !self.batching || $msg.is_express() {`). Upstream's default is `true`.
    pub batching: bool,
    /// `allocation/mode`: whether a link's queue allocates the batches its lanes may hold when
    /// it is shaped at Established, or the first time each is wanted. Upstream's default is the
    /// second.
    pub allocation: crate::link::QueueAllocation,
    /// What a message that may be dropped does when another sender holds the conduit (or the
    /// session) it would be staged on: a blocking sender holds it across its own wait for room,
    /// up to `wait_before_close`. And whether its sender is told of a drop, that one or one for
    /// want of room ([`HeldDrop::tells`]). The profile's, not a key of a zenoh configuration.
    pub held_drop: HeldDrop,
    /// The `tx-fragment-credit` policy, in a build with that capability: whether a chain of
    /// fragments draws on the session's fragment budget (`set_fragment_tx_budget`). `true` is
    /// zenoh's chain, whose budget is unbounded until a host declares one; `false` is
    /// zenoh-pico's, which draws on nothing. A chain cut short once some of it left ends with the
    /// stop fragment that tells the peer to let go of it whatever this says, in a build with the
    /// capability; a build without it has neither.
    pub fragment_credit: bool,
    /// The `query-replies-with-final` policy, in a build with that capability: whether the
    /// replies a face's queryables make wait in their conduits' open frames for the query's
    /// `Final` and leave with it in one send (`SessionLinkActions::hold_replies`). `true` is
    /// zenoh's queue, whose pipeline gathers what is staged while its writer is busy; `false` is
    /// zenoh-pico's, which sends each reply as its callback makes it and the `Final` after them.
    /// A build without the capability holds none.
    pub replies_with_final: bool,
    /// How a query's answers are sent, its replies and its `Final`: as messages that may not be
    /// dropped whatever the congestion control of the QoS each carries (`true`), as zenoh-pico sends
    /// each: a reply (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `if (_z_send_n_msg(zn, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL) != _Z_RES_OK) {`),
    /// the `Final` ending a query's replies and the one answering a put or a delete sent as a request,
    /// with no QoS written into it (`vendor/zenoh-pico/src/net/query.c` @
    /// `z_result_t ret = _z_send_n_msg(session, &z_msg, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL);`,
    /// `vendor/zenoh-pico/src/session/rx.c` @
    /// `z_result_t ret = _z_send_n_msg(zn, &final, Z_RELIABILITY_RELIABLE, Z_CONGESTION_CONTROL_BLOCK, NULL);`),
    /// or by that congestion control (`false`), as zenoh's queue reads it off each message's
    /// `ext_qos`
    /// (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `NetworkBodyRef::ResponseFinal(msg) => msg.ext_qos.get_congestion_control(),`). The
    /// profile's, not a key of a zenoh configuration.
    pub answers_block: bool,
    /// Whether an end of a link asked from outside the session machine
    /// (`SessionLinkActions::tell_link_end`) tells its peer with a Close (`true`, zenoh's), or
    /// says nothing and leaves the peer to read the end of the stream behind everything the link
    /// held (`false`), as zenoh-pico's close writes nothing on its transport
    /// (`vendor/zenoh-pico/src/session/utils.c` @ `z_result_t _z_session_close(_z_session_t *zn) {`).
    /// What the link holds is written before its stream ends either way, and the machine's own
    /// closes (a lease's expiry among them) are not this setting's. The `close-tells-peers` policy
    /// of the snapshot the queue is built from.
    pub tells_its_end: bool,
    /// The `droppable` policy: which messages the queue may drop when their link has no room
    /// within their wait ([`Self::drops`]). Held in no byte where the build's domain is one
    /// value.
    pub droppable: crate::policy_binding::Bound<
        crate::policy::Droppable,
        { <crate::policy::Droppable as crate::policy_binding::PolicyValue>::HELD },
    >,
}

// A send reads the waits and nothing past them.
const _: () = assert!(core::mem::offset_of!(TxQueueConf, batching_time_limit_us) <= 40);

/// What a droppable message does when the conduit it would be staged on is held by another
/// sender ([`TxQueueConf::held_drop`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldDrop {
    /// Ask the link for room without the conduit, out of the message's own `wait_before_drop`,
    /// and drop it when there is none in that time: zenoh bounds a droppable message's whole wait
    /// so (`commons/zenoh-config/src/defaults.rs` @ `wait_before_drop: 1000,`).
    WaitForRoom,
    /// Ask as [`Self::WaitForRoom`] does, and tell the sender where it is dropped.
    WaitThenTell,
    /// Drop it at once, asking the link nothing: zenoh-pico's dropping send tries the transport's
    /// lock and drops the message when it is held
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).
    DropAtOnce,
}

impl HeldDrop {
    /// Whether a droppable message behind another sender asks its link for room before it is
    /// dropped.
    pub const fn waits(self) -> bool {
        matches!(self, Self::WaitForRoom | Self::WaitThenTell)
    }

    /// Whether the sender of a droppable message is told that it was dropped, wherever it was, but for a
    /// peer's put that no link had room for, which the `peer-drop-told` policy answers:
    /// zenoh answers a congestion drop as a message sent
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`),
    /// and zenoh-pico's put fails
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_Z_INFO("Dropping zenoh message because of congestion control");`).
    pub const fn tells(self) -> bool {
        !matches!(self, Self::WaitForRoom)
    }
}

impl TxQueueConf {
    /// The queue of a link that states `wait_us` for its wait for room: what a message that may
    /// not be dropped waits, and the most that one that may be waits in all, whatever fragments of
    /// it leave.
    #[cfg(feature = "link-times")]
    pub fn state_send_wait(&mut self, wait_us: u64) {
        self.wait_before_close_us = wait_us;
        self.wait_before_drop_us = self.wait_before_drop_us.min(wait_us);
        self.max_wait_before_drop_fragments_us = self
            .max_wait_before_drop_fragments_us
            .min(wait_us.saturating_sub(self.wait_before_drop_us));
    }
}

/// R2926 — upstream's default
/// `transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments`
/// (`commons/zenoh-config/src/defaults.rs` @ `max_wait_before_drop_fragments: 50000,`).
pub const MAX_WAIT_BEFORE_DROP_FRAGMENTS_US: u64 = 50_000;

/// The `tx-no-progress-deadline` policy of `policy`, in the form [`TxQueueConf::no_progress_us`]
/// carries it: the window of `TX_NO_PROGRESS_WINDOW_US` as `limits` holds it when the policy is
/// on, and none (upstream's behaviour) when it is off. A window no shorter than the total wait of
/// `limits` ends with it, so a session that states a shorter wait and no window opens
/// ([`TxQueueConf::validate`]), and one that waits for nothing has no window.
const fn no_progress_us(policy: &SessionPolicy, limits: &SessionLimits) -> Option<u64> {
    if !policy.tx_no_progress_deadline() {
        return None;
    }
    let window_us = limits.tx_no_progress_window_us() as u64;
    let total_us = limits.wait_before_close_us() as u64;
    if window_us <= total_us {
        Some(window_us)
    } else if total_us == 0 {
        None
    } else {
        Some(total_us)
    }
}

/// `PICO_TX_QUEUE_SIZE` as `limits` holds it, as the size of a queue: upstream's
/// `MIN_SIZE..=MAX_SIZE`, the nearest end for a value outside it, so that no snapshot can make the
/// configuration the session refuses at `validate`.
const fn pico_queue_size(limits: &SessionLimits) -> usize {
    use crate::link::TxQueueShape;
    let size = limits.pico_tx_queue_size();
    if size < TxQueueShape::MIN_SIZE {
        TxQueueShape::MIN_SIZE
    } else if size > TxQueueShape::MAX_SIZE {
        TxQueueShape::MAX_SIZE
    } else {
        size
    }
}

/// Why a [`TxQueueConf`] is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxQueueConfError {
    /// A queue size outside upstream's accepted range.
    SizeOutOfRange(TxQueueSizeOutOfRange),
    /// A no-progress window that is zero, which can never be met, or longer than the total
    /// wait, which could never be the bound that comes first.
    NoProgressWindow {
        /// The window asked for, in microseconds.
        window_us: u64,
        /// The total wait it is held against, `wait_before_close_us`.
        total_us: u64,
    },
}

impl From<TxQueueSizeOutOfRange> for TxQueueConfError {
    fn from(size: TxQueueSizeOutOfRange) -> Self {
        Self::SizeOutOfRange(size)
    }
}

/// R2924 — a queue size outside upstream's accepted range, which upstream's
/// config validator refuses (`QueueSizeConf::MIN..=QueueSizeConf::MAX`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxQueueSizeOutOfRange {
    /// The `Priority` wire byte whose size was out of range.
    pub priority_byte: u8,
    /// The size given.
    pub size: usize,
}

impl TxQueueConf {
    /// Upstream's queue sizes and waits, with the four policies the queue carries
    /// (`tx-no-progress-deadline`, `tx-expiry-keeps-session`, `close-tells-peers`, `droppable`) as
    /// `policy` holds them: the queue a
    /// creator builds beside the snapshots it hands the session in [`SessionInitParams::policy`]
    /// and [`SessionInitParams::limits`], whose `TX_NO_PROGRESS_WINDOW_US` is the window and whose
    /// `WAIT_BEFORE_DROP_US` and `WAIT_BEFORE_CLOSE_US` are the two waits.
    pub const fn of_snapshot(policy: &SessionPolicy, limits: &SessionLimits) -> Self {
        Self {
            no_progress_us: no_progress_us(policy, limits),
            wait_before_drop_us: limits.wait_before_drop_us() as u64,
            wait_before_close_us: limits.wait_before_close_us() as u64,
            expiry_keeps_session: policy.tx_expiry_keeps_session(),
            tells_its_end: policy.close_tells_peers(),
            droppable: crate::policy_binding::Bound::inside(policy.droppable()),
            ..Self::upstream()
        }
    }

    /// Upstream's queue sizes and waits, with the four policies the queue carries at upstream's
    /// behaviour: no window but the total wait, an expiry that closes the session, a close that
    /// tells the peer, and a
    /// best-effort message dropped for want of room as one whose congestion control is drop.
    ///
    /// This is the queue a zenoh configuration's `transport/link/tx/queue` section describes
    /// before any session holds it, and the queue of a push that is never made to wait. A
    /// session's queue is built with [`Self::of_snapshot`] from the snapshots it is handed,
    /// which is where the policies and the window are decided.
    pub const fn upstream() -> Self {
        Self {
            sizes: [crate::link::TxQueueShape::DEFAULT_SIZE; crate::qos::Priority::NUM],
            wait_before_drop_us: WAIT_BEFORE_DROP_US,
            max_wait_before_drop_fragments_us: MAX_WAIT_BEFORE_DROP_FRAGMENTS_US,
            wait_before_close_us: WAIT_BEFORE_CLOSE_US,
            no_progress_us: None,
            expiry_keeps_session: false,
            batching: true,
            batching_time_limit_us: crate::link::BATCHING_TIME_LIMIT_US,
            allocation: crate::link::QueueAllocation::Lazy,
            held_drop: HeldDrop::WaitForRoom,
            fragment_credit: true,
            replies_with_final: true,
            answers_block: false,
            tells_its_end: true,
            droppable: crate::policy_binding::Bound::inside(
                crate::policy::Droppable::BestEffortOrDrop,
            ),
        }
    }

    /// zenoh-pico's transmit model: a DROP message waits for room as long as a
    /// BLOCK one does.
    ///
    /// pico has no bounded outbound queue. Its `_z_transport_tx_send_n_msg`
    /// drops a `Z_CONGESTION_CONTROL_DROP` message only when the transport's TX
    /// mutex is already held (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`),
    /// and otherwise writes on the calling thread, blocking in the socket write.
    /// A full socket therefore slows a pico put and never drops it. wz's queue
    /// is bounded, so the nearest equivalent is a drop deadline no shorter than
    /// the close deadline: the sender waits for the writer as pico's would wait
    /// for the socket, and a peer that never drains is still bounded by
    /// `wait_before_close`.
    ///
    /// The lock half of that send is kept as it is: a DROP message whose conduit another sender
    /// holds is dropped at once, with nothing asked of the link ([`HeldDrop::DropAtOnce`]), unless
    /// the `tx-held-wait` policy has it wait for room as zenoh's queue does
    /// ([`HeldDrop::WaitForRoom`]). The long drop deadline is the socket's half, the wait of a
    /// sender that holds the conduit.
    ///
    /// The queue holds `PICO_TX_QUEUE_SIZE` batches per priority and not upstream's two: a put of
    /// pico writes on its own thread, where here a second thread writes, and a lane of four
    /// frames of 1 KiB made the two wait for each other after every four.
    ///
    /// The policies the queue carries, `tx-fragment-credit`, which decides whether its chains
    /// end as zenoh's do, `tx-held-wait`, which decides what a held conduit costs,
    /// `query-replies-with-final`, which decides whether replies wait for their `Final`,
    /// `close-tells-peers`, which decides whether a close is told, and `droppable`, which decides what may be dropped for want of room, are taken from
    /// `policy`, and the queue size, the wait (`WAIT_BEFORE_CLOSE_US`) and the window of
    /// `tx-no-progress-deadline` from `limits`, the two snapshots of the session the queue is
    /// built for.
    pub const fn pico_of_snapshot(policy: &SessionPolicy, limits: &SessionLimits) -> Self {
        Self {
            sizes: [pico_queue_size(limits); crate::qos::Priority::NUM],
            wait_before_drop_us: limits.wait_before_close_us() as u64,
            max_wait_before_drop_fragments_us: 0,
            wait_before_close_us: limits.wait_before_close_us() as u64,
            no_progress_us: no_progress_us(policy, limits),
            expiry_keeps_session: policy.tx_expiry_keeps_session(),
            batching: true,
            batching_time_limit_us: crate::link::BATCHING_TIME_LIMIT_US,
            allocation: crate::link::QueueAllocation::Lazy,
            held_drop: if policy.tx_held_wait() {
                HeldDrop::WaitThenTell
            } else {
                HeldDrop::DropAtOnce
            },
            fragment_credit: policy.tx_fragment_credit(),
            replies_with_final: policy.query_replies_with_final(),
            answers_block: true,
            tells_its_end: policy.close_tells_peers(),
            droppable: crate::policy_binding::Bound::inside(policy.droppable()),
        }
    }

    /// Whether a message sent `reliable` under `congestion` may be dropped when its link has no
    /// room within its wait, by the queue's `droppable` policy (`Droppable::drops`).
    pub const fn drops(&self, reliable: bool, congestion: crate::qos::CongestionControl) -> bool {
        self.droppable.get().drops(reliable, congestion)
    }

    /// Whether an answer to a query whose congestion control is `congestion` may be dropped when its link
    /// has no room within its wait: none may in a queue that sends each as one that blocks
    /// (`Self::answers_block`).
    pub const fn drops_answer(&self, congestion: crate::qos::CongestionControl) -> bool {
        !self.answers_block && self.drops(true, congestion)
    }

    /// Refuse a size outside `1..=16`, as upstream's config does, and a no-progress window
    /// that is zero or longer than the total wait.
    pub fn validate(&self) -> Result<(), TxQueueConfError> {
        use crate::link::TxQueueShape;
        for (byte, &size) in self.sizes.iter().enumerate() {
            if !(TxQueueShape::MIN_SIZE..=TxQueueShape::MAX_SIZE).contains(&size) {
                return Err(TxQueueSizeOutOfRange {
                    priority_byte: byte as u8,
                    size,
                }
                .into());
            }
        }
        if let Some(window_us) = self.no_progress_us {
            if window_us == 0 || window_us > self.wait_before_close_us {
                return Err(TxQueueConfError::NoProgressWindow {
                    window_us,
                    total_us: self.wait_before_close_us,
                });
            }
        }
        Ok(())
    }

    /// The shape a link of a session with this configuration takes at
    /// Established, given whether the session negotiated QoS, the link's
    /// negotiated batch MTU, the session's configured batch size, the unit
    /// a lane's bound counts in ([`crate::link::TxQueueShape::queue_unit_bytes`]),
    /// and the session's keep-alive interval in microseconds, the wait of the
    /// link's close ([`crate::link::TxPipeline::close_wait_us`]).
    /// The unit is never less than the batch MTU.
    pub const fn shape(
        &self,
        qos: bool,
        batch_bytes: usize,
        configured_batch_bytes: usize,
        keep_alive_us: u64,
    ) -> crate::link::TxQueueShape {
        // A write waits again whole at each byte its stream takes, which is what the no-progress
        // window measures.
        let write_wait_us = match self.no_progress_us {
            Some(window_us) => window_us,
            None => self.wait_before_close_us,
        };
        crate::link::TxQueueShape {
            sizes: self.sizes,
            qos,
            batch_bytes,
            queue_unit_bytes: if configured_batch_bytes > batch_bytes {
                configured_batch_bytes
            } else {
                batch_bytes
            },
            pipeline: crate::link::TxPipeline {
                batching_time_limit_us: self.batching_time_limit_us,
                allocation: self.allocation,
                close_wait_us: keep_alive_us,
                write_wait_us,
            },
        }
    }
}

/// The key an accepting session signs its cookies with
/// ([`SessionInitParams::cookie_signing_key`]).
///
/// Held only where the session machine has its accepting role (`session-unicast-accept`) in its
/// stateless form (`accept-cookie`): an initiator neither signs nor checks a cookie of its own, and
/// an acceptor that holds each accept itself mints none, so a build without either holds no key,
/// draws none and wipes none. There is no key that stands in for a missing one: without them the
/// value is empty, and no cookie verifies under it (`Self::decode`, which a build without
/// `accept-cookie` does not have). It is made from a [`SigningKey`] or drawn ([`Self::draw`])
/// the same way in every build, so a caller that makes parameters names no feature.
#[derive(Debug, Clone)]
pub struct CookieKey {
    #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
    key: SigningKey,
}

impl CookieKey {
    /// A key drawn from `source`, as [`SigningKey::from_entropy`] draws one. A build that mints
    /// no cookie (no accepting role, or one without `accept-cookie`) draws nothing, and its draw is
    /// never refused.
    #[inline]
    pub fn draw<E: crate::entropy::EntropySource + ?Sized>(
        source: &mut E,
    ) -> Result<Self, crate::entropy::EntropyUnavailable> {
        #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
        {
            Ok(Self {
                key: SigningKey::from_entropy(source)?,
            })
        }
        #[cfg(not(all(feature = "session-unicast-accept", feature = "accept-cookie")))]
        {
            let _ = source;
            Ok(Self {})
        }
    }

    /// A key drawn as [`Self::draw`] draws one, whose MACs are built on `hash`
    /// ([`SigningKey::from_entropy_hashed_by`]): the SHA-256 of the image's secure channel where
    /// it has one, so the image links one compression. A build that mints no cookie draws nothing
    /// and hashes nothing.
    // Always inlined: in a build that mints no cookie, `hash` is then named by no code, so the
    // function it names is not linked for it.
    #[inline(always)]
    pub fn draw_hashed_by<E: crate::entropy::EntropySource + ?Sized>(
        source: &mut E,
        hash: crate::signing_key::Sha256Two,
    ) -> Result<Self, crate::entropy::EntropyUnavailable> {
        #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
        {
            Ok(Self {
                key: SigningKey::from_entropy_hashed_by(source, hash)?,
            })
        }
        #[cfg(not(all(feature = "session-unicast-accept", feature = "accept-cookie")))]
        {
            let _ = (source, hash);
            Ok(Self {})
        }
    }

    /// The state `cookie` carries when this node minted it under this key
    /// ([`crate::accept_cookie::decode_accept_cookie`]): `None` when it does not verify, and
    /// always in a build without the accepting role, which holds no key and so minted no cookie.
    #[cfg(feature = "accept-cookie")]
    pub fn decode(&self, cookie: &[u8]) -> Option<crate::accept_cookie::AcceptCookieState> {
        #[cfg(feature = "session-unicast-accept")]
        {
            crate::accept_cookie::decode_accept_cookie(&self.key, cookie).ok()
        }
        #[cfg(not(feature = "session-unicast-accept"))]
        {
            let _ = cookie;
            None
        }
    }

    /// The key the accepting role mints and checks its cookies with.
    #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
    pub fn signing_key(&self) -> &SigningKey {
        &self.key
    }
}

#[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
impl From<SigningKey> for CookieKey {
    fn from(key: SigningKey) -> Self {
        Self { key }
    }
}

/// A build that mints no cookie keeps no key: the one handed in is wiped as it goes.
#[cfg(not(all(feature = "session-unicast-accept", feature = "accept-cookie")))]
impl From<SigningKey> for CookieKey {
    fn from(_key: SigningKey) -> Self {
        Self {}
    }
}

#[cfg(feature = "session-unicast")]
impl SessionInitParams {
    /// The bundle with its settings held as `H` holds them.
    pub(crate) fn held_by<H: crate::session_settings::SettingsOwned>(
        self,
    ) -> SessionInitParams<H::Policy, H::Limits> {
        let Self {
            whatami,
            zid,
            seq_num_res,
            req_id_res,
            batch_size,
            lease_ms,
            keep_alive,
            initial_sn,
            cookie,
            cookie_signing_key,
            region,
            tx_queue,
            link_rx,
            policy,
            limits,
        } = self;
        SessionInitParams {
            whatami,
            zid,
            seq_num_res,
            req_id_res,
            batch_size,
            lease_ms,
            keep_alive,
            initial_sn,
            cookie,
            cookie_signing_key,
            region,
            tx_queue,
            link_rx,
            policy: H::policy(policy),
            limits: H::limits(limits),
        }
    }
}

impl<P: core::borrow::Borrow<SessionPolicy>, M> SessionInitParams<P, M> {
    /// Whether a session opened with these parameters owes its peer a Close carrying EXPIRED
    /// when it lets go of a link it can still write to (its own lease ran out, a send failed, the
    /// peer's stream ended), as its `loss-close` policy states: a client's session under
    /// `client-sessions`, as zenoh-pico's client, and every session under `every-session`. The
    /// Close is code only a build with `lease-expiry-close` carries
    /// ([`crate::close_reason::LEASE_EXPIRY_CLOSES`]); without it the link ends with nothing
    /// written whatever this says.
    pub fn loss_tells_peer(&self) -> bool {
        use crate::policy::LossClose;
        match self.policy.borrow().loss_close() {
            LossClose::ClientSessions => self.whatami == WhatAmI::Client,
            LossClose::EverySession => true,
            LossClose::Never => false,
        }
    }
}

impl<P, M> SessionInitParams<P, M> {
    /// R311kj — the EFFECTIVE advertised batch budget: `0` is wz's
    /// internal "unset" sentinel and must never reach the wire — a
    /// zenoh-pico peer adopts a literal 0 verbatim
    /// (unicast/transport.c:135-136) and sizes a 0-byte TX wbuf from it
    /// (transport.c:47-49), bricking the session. The configured half of
    /// what a session advertises: `SessionLinkActions::own_batch_advertisement`
    /// caps it by the link's receive capacity, and that capped value is what
    /// every advertisement and own-side comparison reads (the Init wire
    /// write, `init_ack_params`' capping min, the R311kc InitAck validator's
    /// own side, and `negotiated_batch_mtu`'s own arm) — so the wire value
    /// and every comparison against it stay one value (the R311kd
    /// zero-sentinel patched only the wz<->wz MTU consult; this closes the
    /// wire emission itself).
    pub fn effective_batch_size(&self) -> u16 {
        match self.batch_size {
            0 => 65535,
            n => n,
        }
    }
}

#[cfg(test)]
mod shape_tests {
    use super::TxQueueConf;

    /// Upstream's queue under the build defaults' policies.
    fn zenoh_queue() -> TxQueueConf {
        TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        )
    }

    /// A lane is bounded in the session's configured batch size, so a link
    /// that sends datagrams does not shrink it to two datagrams; and a
    /// configured size below what the link sends never lowers the unit under
    /// the batch the link really sends.
    #[test]
    fn a_lane_is_counted_in_the_configured_batch_and_never_below_the_links() {
        let conf = zenoh_queue();
        let keep_alive_us = crate::link::DEFAULT_KEEP_ALIVE_US;
        let udp = conf.shape(true, 1450, 65535, keep_alive_us);
        assert_eq!((udp.batch_bytes, udp.queue_unit_bytes), (1450, 65535));
        let small = conf.shape(true, 2048, 1024, keep_alive_us);
        assert_eq!((small.batch_bytes, small.queue_unit_bytes), (2048, 2048));
    }

    /// The batching bound a session is configured with is the one its links' writers are
    /// handed at Established, and a session configured with none hands them the writer's own.
    #[test]
    fn the_batching_bound_reaches_the_shape_a_link_takes() {
        let bare = zenoh_queue().shape(true, 65535, 65535, crate::link::DEFAULT_KEEP_ALIVE_US);
        assert_eq!(bare.pipeline, crate::link::TxPipeline::DEFAULT);
        assert_eq!(
            bare.pipeline.batching_time_limit_us,
            crate::link::BATCHING_TIME_LIMIT_US
        );
        let configured = TxQueueConf {
            batching_time_limit_us: 3_000,
            allocation: crate::link::QueueAllocation::Init,
            wait_before_close_us: 4_321,
            ..zenoh_queue()
        };
        let shaped = configured.shape(true, 65535, 65535, 1_234).pipeline;
        assert_eq!(shaped.batching_time_limit_us, 3_000);
        assert_eq!(shaped.allocation, crate::link::QueueAllocation::Init);
        assert_eq!(
            shaped.close_wait_us, 1_234,
            "the close waits the interval it is told"
        );
        assert_eq!(
            shaped.write_wait_us, 4_321,
            "a write in its call waits as a message that may not be dropped does"
        );
        let windowed = TxQueueConf {
            no_progress_us: Some(321),
            ..configured
        };
        let windowed = windowed.shape(true, 65535, 65535, 1_234).pipeline;
        assert_eq!(
            windowed.write_wait_us, 321,
            "and no longer than the window of a message no byte of which goes out"
        );
    }
}

#[cfg(test)]
mod cookie_tests {
    use super::{cookie_bytes, COOKIE_MAX};

    /// A cookie written from an array is that array, byte for byte, from none up to the
    /// capacity itself.
    #[test]
    fn a_cookie_is_the_array_it_was_written_from() {
        assert_eq!(
            cookie_bytes([0xC0, 0xC1, 0xC2]).as_slice(),
            &[0xC0u8, 0xC1, 0xC2][..]
        );
        assert!(cookie_bytes([]).is_empty());
        assert_eq!(cookie_bytes([7u8; COOKIE_MAX]).len(), COOKIE_MAX);
    }
}

#[cfg(test)]
mod tcp_rule_tests {
    use super::{LinkRxConf, TcpLinkMtu};

    /// A session whose ABI states no rule keeps zenoh's where the build carries it, and
    /// zenoh-pico's, which asks no link for its connection, where it does not. Turned red by a
    /// default that names one rule in both builds.
    #[test]
    fn a_session_of_no_stated_rule_keeps_the_one_its_build_carries() {
        let rule = LinkRxConf::default().tcp_mtu;
        assert_eq!(rule, TcpLinkMtu::BUILD);
        assert_eq!(rule != TcpLinkMtu::Widest, TcpLinkMtu::READS_CONNECTION);
    }
}

#[cfg(all(test, feature = "tcp-mss-batch"))]
mod tcp_mtu_tests {
    use super::{TcpLinkMtu, TcpMss};

    /// zenoh's rule over the MSS values a Linux loopback reads: the accepting socket's 32,768
    /// before any data, the dialling socket's 32,741, and an Ethernet path's 1,440 over IPv6.
    #[test]
    fn zenohs_rule_rounds_down_to_a_multiple_of_half_the_mss() {
        let rule = TcpLinkMtu::HalfMssMultiple;
        assert_eq!(rule.mtu(false, TcpMss::Read(32_768)), 49_152);
        assert_eq!(rule.mtu(false, TcpMss::Read(32_741)), 65_480);
        assert_eq!(rule.mtu(true, TcpMss::Read(1_440)), 64_800);
    }

    /// The header alone where no MSS is read, half the header rule's MTU where the read failed,
    /// and the header alone for an MSS that halves to nothing.
    #[test]
    fn zenohs_rule_without_an_mss_keeps_to_the_header() {
        let rule = TcpLinkMtu::HalfMssMultiple;
        assert_eq!(rule.mtu(false, TcpMss::Unread), 65_495);
        assert_eq!(rule.mtu(true, TcpMss::Unread), 65_475);
        assert_eq!(rule.mtu(false, TcpMss::Failed), 65_494);
        assert_eq!(rule.mtu(false, TcpMss::Read(1)), 65_495);
    }

    /// The rule finds the multiple zenoh's search adds its way to, for every MSS a read can give
    /// up to one past the widest segment's: the search, written as zenoh writes it, is the oracle.
    /// Turned red by the multiple taken at or past the MTU, or one short of the largest below it.
    #[test]
    fn zenohs_rule_finds_the_multiple_its_search_finds() {
        let searched = |mtu: u32, mss: u32| {
            let half = mss / 2;
            if half == 0 {
                return mtu as usize;
            }
            let mut tgt = half;
            while (tgt + half) < mtu {
                tgt += half;
            }
            mtu.min(tgt) as usize
        };
        for (v6, mtu) in [(false, 65_495u32), (true, 65_475)] {
            for mss in 0..=u32::from(u16::MAX) * 2 + 1 {
                assert_eq!(
                    TcpLinkMtu::HalfMssMultiple.mtu(v6, TcpMss::Read(mss)),
                    searched(mtu, mss),
                    "MSS {mss}, IPv6 {v6}"
                );
            }
        }
    }

    /// zenoh-pico's rule is the widest batch whatever the connection reads.
    #[test]
    fn picos_rule_is_the_widest_batch() {
        for mss in [
            TcpMss::Read(32_768),
            TcpMss::Read(1_440),
            TcpMss::Failed,
            TcpMss::Unread,
        ] {
            assert_eq!(TcpLinkMtu::Widest.mtu(false, mss), 65_535);
            assert_eq!(TcpLinkMtu::Widest.mtu(true, mss), 65_535);
        }
    }
}

#[cfg(test)]
mod keep_alive_tests {
    use super::{KeepAliveConf, PICO_LEASE_EXPIRE_FACTOR};

    /// Each original's count divides the lease it is given. Turned red by one count read for both.
    #[test]
    fn a_lease_is_divided_by_the_count_of_its_original() {
        assert_eq!(KeepAliveConf::ZENOH.interval_ms(10_000), 2_500);
        assert_eq!(KeepAliveConf::PICO.interval_ms(10_000), 3_333);
    }

    /// What no session was given is what every wz session kept: pico's cadence.
    #[test]
    fn the_default_is_the_cadence_wz_sessions_kept_before_it_was_a_value() {
        assert_eq!(KeepAliveConf::default(), KeepAliveConf::PICO);
        assert_eq!(KeepAliveConf::PICO.per_lease, PICO_LEASE_EXPIRE_FACTOR);
        assert_ne!(KeepAliveConf::default(), KeepAliveConf::ZENOH);
        // The capacity model, which compiles without this module, divides by its own constant;
        // it is the default's, or the bounds it computes are for another cadence.
        assert_eq!(
            u64::from(KeepAliveConf::default().per_lease),
            crate::lease::LEASE_EXPIRE_FACTOR
        );
    }

    /// The interval is never zero (the emitter would spin on it), and a count of zero reads as
    /// one rather than dividing by it.
    #[test]
    fn a_degenerate_lease_or_count_never_gives_a_zero_interval() {
        assert_eq!(KeepAliveConf::new(3).interval_ms(0), 1);
        assert_eq!(KeepAliveConf::new(4).interval_ms(2), 1);
        assert_eq!(KeepAliveConf::new(0).interval_ms(10_000), 10_000);
    }
}

#[cfg(test)]
mod cookie_bound_tests {
    use super::{
        keeps_cookie, session_bytes, store_session_bytes, SessionBytes, COOKIE_FIELD_MAX,
        COOKIE_MAX,
    };

    /// `COOKIE_FIELD_MAX` is the capacity the INIT body declares for its cookie, read from its
    /// source, so a codec that changed it would fail here and not leave the bound's ceiling a copy of
    /// a number that moved. The OPEN body's cookie has no bound: its source carries no `max-size` on
    /// the field, which is why the ceiling is the INIT body's.
    #[test]
    fn the_ceiling_is_the_capacity_the_init_body_declares() {
        let open =
            std::fs::read_to_string(wz_codegen_build::data("sources/codecs/open_body.scxml"))
                .expect("open body source");
        let at = open
            .find("sce:length-field=\"cookie_len\"")
            .expect("the open cookie field");
        let element = &open[open[..at].rfind('<').unwrap()..at + open[at..].find("/>").unwrap()];
        assert!(
            !element.contains("sce:max-size"),
            "the OPEN cookie field now has a bound: {element:?}"
        );
        let init =
            std::fs::read_to_string(wz_codegen_build::data("sources/codecs/init_body.scxml"))
                .expect("init body source");
        // The element that carries the cookie's length field, whole: its attributes may run over
        // several lines.
        let at = init
            .find("sce:length-field=\"cookie_len\"")
            .expect("init_body.scxml declares no cookie_len field");
        let start = init[..at]
            .rfind('<')
            .expect("the field is inside an element");
        let end = at + init[at..].find("/>").expect("the element is closed");
        let element = &init[start..end];
        assert!(
            element.contains(&std::format!("sce:max-size=\"{COOKIE_FIELD_MAX}\"")),
            "init_body.scxml: the cookie field is {element:?}, not {COOKIE_FIELD_MAX} bytes"
        );
    }

    /// The build's bound is in range (the build refuses one that is not), and the fixed form keeps a
    /// cookie that fits and none that does not, where the growable form keeps any.
    #[test]
    fn a_cookie_longer_than_the_buffer_is_not_kept_on_the_fixed_profile() {
        assert!((1..=COOKIE_FIELD_MAX).contains(&COOKIE_MAX));
        assert!(session_bytes::<8>(&[7; 8]).is_some());
        let too_long = session_bytes::<8>(&[7; 9]);
        #[cfg(feature = "session-fixed-storage")]
        assert!(too_long.is_none());
        #[cfg(not(feature = "session-fixed-storage"))]
        assert_eq!(too_long.map(|b| b.len()), Some(9));
    }

    /// The read that refuses a cookie and the store that keeps it judge by one rule: a cookie of
    /// the bound is kept, and one a byte longer is kept exactly when the store keeps it, which is
    /// never on the fixed form. Turned red by a read that judges a cookie by a rule of its own.
    #[test]
    fn a_cookie_is_kept_by_the_rule_its_store_keeps_by() {
        assert!(keeps_cookie(COOKIE_MAX));
        let mut slot: Option<SessionBytes<COOKIE_MAX>> = None;
        store_session_bytes(&mut slot, &[7u8; COOKIE_MAX]);
        assert_eq!(slot.as_deref().map(<[u8]>::len), Some(COOKIE_MAX));
        store_session_bytes(&mut slot, &[7u8; COOKIE_MAX + 1]);
        assert_eq!(keeps_cookie(COOKIE_MAX + 1), slot.is_some());
        #[cfg(feature = "session-fixed-storage")]
        assert!(!keeps_cookie(COOKIE_MAX + 1));
        #[cfg(not(feature = "session-fixed-storage"))]
        assert!(keeps_cookie(COOKIE_MAX + 1));
    }

    /// A slot written in place holds what was written last, whatever it held before; one written
    /// a value the fixed form cannot hold holds none, as `session_bytes` answers. The calls name no
    /// capacity: the slot's own type decides, on the growable form too, whose type names none.
    #[test]
    fn a_slot_written_in_place_holds_the_last_value_that_fits() {
        let mut slot: Option<SessionBytes<8>> = None;
        store_session_bytes(&mut slot, &[1, 2, 3]);
        assert_eq!(slot.as_deref(), Some(&[1u8, 2, 3][..]));
        store_session_bytes(&mut slot, &[9; 8]);
        assert_eq!(slot.as_deref(), Some(&[9u8; 8][..]));
        store_session_bytes(&mut slot, &[4]);
        assert_eq!(slot.as_deref(), Some(&[4u8][..]));
        store_session_bytes(&mut slot, &[7; 9]);
        #[cfg(feature = "session-fixed-storage")]
        assert_eq!(slot, None);
        #[cfg(not(feature = "session-fixed-storage"))]
        assert_eq!(slot.as_deref(), Some(&[7u8; 9][..]));
    }
}

#[cfg(test)]
mod rx_pool_tests {
    use super::LinkRxConf;
    use crate::link::RxPoolShape;

    /// A link keeps `buffer_size` over its batch of receive buffers, the quotient rounded down:
    /// six widest batches over a batch of 20 000 bytes are 19 buffers, two are 6. Turned red by a
    /// count over another divisor than the batch it is handed (`LinkRxConf::pool_shape`), or one
    /// rounded up.
    #[test]
    fn a_link_pools_its_buffer_size_over_its_batch() {
        let six = LinkRxConf {
            buffer_size: 6 * 65_535,
            ..LinkRxConf::default()
        };
        assert_eq!(
            six.pool_shape(20_000),
            RxPoolShape {
                buffers: 19,
                batch_bytes: 20_000
            }
        );
        let two = LinkRxConf {
            buffer_size: 2 * 65_535,
            ..LinkRxConf::default()
        };
        assert_eq!(two.pool_shape(20_000).buffers, 6);
        assert_eq!(
            LinkRxConf::default().pool_shape(65_535).buffers,
            1,
            "CONTROL: the default size is one widest batch"
        );
    }

    /// A size below one batch, or a batch of no bytes, still keeps one buffer, as upstream raises
    /// a count of 0 to 1. Turned red by a pool of no buffer, or a division by 0.
    #[test]
    fn a_size_below_one_batch_keeps_one_buffer() {
        let small = LinkRxConf {
            buffer_size: 1_000,
            ..LinkRxConf::default()
        };
        assert_eq!(small.pool_shape(20_000).buffers, 1);
        assert_eq!(small.pool_shape(0).buffers, 1);
    }
}

#[cfg(test)]
mod no_progress_tests {
    use super::{TxQueueConf, TxQueueConfError, WAIT_BEFORE_CLOSE_US};
    use crate::limits::SessionLimits;
    use crate::policy::SessionPolicy;

    /// Upstream's queue under the build defaults' policies.
    fn zenoh_queue() -> TxQueueConf {
        TxQueueConf::of_snapshot(
            &SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        )
    }

    /// The pico ABI's queue under the build defaults' policies.
    fn pico_queue() -> TxQueueConf {
        TxQueueConf::pico_of_snapshot(
            &SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        )
    }

    fn conf(no_progress_us: Option<u64>) -> TxQueueConf {
        TxQueueConf {
            no_progress_us,
            ..zenoh_queue()
        }
    }

    /// The build with no policy states is zenoh-pico's: the total wait alone, and a blocking
    /// message that finds no room is dropped with the session kept, whichever queue reads the
    /// defaults. Upstream zenoh's queue, which closes the session there, is its own
    /// ([`TxQueueConf::upstream`]), which
    /// `upstreams_queue_holds_upstreams_behaviour_and_the_queues_own_numbers` holds. Turned red by a default of the
    /// policy that is not zenoh-pico's value.
    #[test]
    fn a_build_that_states_no_policy_is_picos_behaviour() {
        use crate::policy::TxExpiryKeepsSession;
        assert_eq!(zenoh_queue().no_progress_us, None);
        assert_eq!(pico_queue().no_progress_us, None);
        if !TxExpiryKeepsSession::STATED {
            assert!(zenoh_queue().expiry_keeps_session);
            assert!(pico_queue().expiry_keeps_session);
        }
    }

    /// A droppable message behind a held conduit: zenoh's profile waits for room out of
    /// `wait_before_drop` and tells no drop, pico's drops it at once, as its try-lock does, or
    /// waits under its policy, and tells the drop either way.
    #[test]
    fn each_profile_states_what_a_held_conduit_costs_a_droppable_message() {
        use super::HeldDrop;
        assert_eq!(TxQueueConf::upstream().held_drop, HeldDrop::WaitForRoom);
        assert_eq!(zenoh_queue().held_drop, HeldDrop::WaitForRoom);
        assert_eq!(
            pico_queue().held_drop,
            if SessionPolicy::defaults().tx_held_wait() {
                HeldDrop::WaitThenTell
            } else {
                HeldDrop::DropAtOnce
            }
        );
        for (held_drop, waits, tells) in [
            (HeldDrop::WaitForRoom, true, false),
            (HeldDrop::WaitThenTell, true, true),
            (HeldDrop::DropAtOnce, false, true),
        ] {
            assert_eq!(
                (held_drop.waits(), held_drop.tells()),
                (waits, tells),
                "{held_drop:?}"
            );
        }
    }

    /// A link's own wait for room is the whole wait of a message that may not be dropped, shorter
    /// or longer than the session's, and bounds all a droppable one waits, its fragments' share
    /// with it, never making it longer. Turned red by a droppable wait left at the session's, or by
    /// a fragments' share that takes it past the link's.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_links_own_wait_bounds_a_droppable_message_too() {
        for (stated_us, drop_us, fragments_us) in
            [(300, 300, 0), (1_200, 1_000, 200), (9_000, 1_000, 500)]
        {
            let mut conf = TxQueueConf {
                wait_before_drop_us: 1_000,
                max_wait_before_drop_fragments_us: 500,
                wait_before_close_us: 5_000,
                ..zenoh_queue()
            };
            conf.state_send_wait(stated_us);
            assert_eq!(
                (
                    conf.wait_before_close_us,
                    conf.wait_before_drop_us,
                    conf.max_wait_before_drop_fragments_us
                ),
                (stated_us, drop_us, fragments_us)
            );
        }
    }

    /// zenoh's queue sends a reply and a `Final` by the congestion control of the QoS it carries, and
    /// pico's sends each as one that may not be dropped, as zenoh-pico's queryable does whatever its
    /// query asked, so it drops none. Turned red by a profile that sends its answers the other's way, or
    /// by an answer judged apart from how its queue sends it (`TxQueueConf::drops_answer`).
    #[test]
    fn each_profile_states_how_it_sends_an_answer() {
        use crate::qos::CongestionControl::{Block, Drop};
        assert!(!TxQueueConf::upstream().answers_block);
        assert!(!zenoh_queue().answers_block);
        assert!(pico_queue().answers_block);
        let drops = |queue: TxQueueConf| (queue.drops_answer(Drop), queue.drops_answer(Block));
        assert_eq!(drops(zenoh_queue()), (true, false));
        assert_eq!(drops(pico_queue()), (false, false));
    }

    /// Each queue drops what its session's `droppable` policy says: a best-effort message that
    /// blocks is dropped under `best-effort-or-drop` and waits under `congestion-control`, in the
    /// zenoh queue and the pico one alike, and the queue no session holds drops it as zenoh does.
    /// Turned red by a queue that drops otherwise than its policy (`TxQueueConf::drops`), or a
    /// constructor that does not read the policy.
    #[test]
    fn each_queue_drops_what_its_sessions_droppable_policy_says() {
        use crate::policy::Droppable;
        use crate::qos::CongestionControl;
        let limits = crate::limits::SessionLimits::BUILD;
        let mut seen = 0;
        for value in [Droppable::CongestionControl, Droppable::BestEffortOrDrop] {
            let mut policy = SessionPolicy::defaults();
            // A value outside the build's domain has nothing to select.
            if policy.select_droppable(value).is_err() {
                continue;
            }
            seen += 1;
            let drops = value == Droppable::BestEffortOrDrop;
            for queue in [
                TxQueueConf::of_snapshot(&policy, &limits),
                TxQueueConf::pico_of_snapshot(&policy, &limits),
            ] {
                assert_eq!(
                    queue.drops(false, CongestionControl::Block),
                    drops,
                    "a best-effort blocking message under {value:?}"
                );
                assert!(queue.drops(true, CongestionControl::Drop), "{value:?}");
                assert!(!queue.drops(true, CongestionControl::Block), "{value:?}");
            }
        }
        assert!(seen > 0, "the build's domain holds a value of droppable");
        if <Droppable as crate::policy_binding::PolicyValue>::DOMAIN
            .contains(Droppable::BestEffortOrDrop)
        {
            assert!(TxQueueConf::upstream().drops(false, CongestionControl::Block));
        }
    }

    /// pico's queue waits for room behind a held conduit only under the `tx-held-wait` policy, and
    /// drops at once with it off, as zenoh-pico's try-lock does, telling its sender either way;
    /// zenoh's queue waits whatever the snapshot says. Turned red by `pico_of_snapshot` reading
    /// anything but the policy, or `of_snapshot` reading it.
    #[test]
    fn a_pico_queue_waits_behind_a_held_conduit_only_under_its_policy() {
        use super::HeldDrop;
        use crate::policy::TxHeldWait;
        let limits = crate::limits::SessionLimits::BUILD;
        for (value, held_drop) in [
            (TxHeldWait::On, HeldDrop::WaitThenTell),
            (TxHeldWait::Off, HeldDrop::DropAtOnce),
        ] {
            let mut policy = SessionPolicy::defaults();
            // A value outside the build's domain has nothing to select.
            if policy.select_tx_held_wait(value).is_err() {
                continue;
            }
            assert_eq!(
                TxQueueConf::pico_of_snapshot(&policy, &limits).held_drop,
                held_drop,
                "pico's queue under {value:?}"
            );
            assert_eq!(
                TxQueueConf::of_snapshot(&policy, &limits).held_drop,
                HeldDrop::WaitForRoom,
                "zenoh's queue under {value:?}"
            );
        }
    }

    /// zenoh's queue credits its fragments whatever the snapshot says, as zenoh's chain draws on
    /// its budget; pico's does only under the `tx-fragment-credit` policy, and with the policy
    /// off draws on nothing, as zenoh-pico's does. Turned red by `pico_of_snapshot` reading
    /// anything but the policy, or `of_snapshot` reading it.
    #[test]
    fn a_pico_queue_credits_its_fragments_only_under_its_policy() {
        use crate::policy::TxFragmentCredit;
        assert!(TxQueueConf::upstream().fragment_credit);
        assert!(zenoh_queue().fragment_credit);
        assert_eq!(
            pico_queue().fragment_credit,
            SessionPolicy::defaults().tx_fragment_credit()
        );
        let limits = crate::limits::SessionLimits::BUILD;
        for (value, credits) in [(TxFragmentCredit::On, true), (TxFragmentCredit::Off, false)] {
            let mut policy = SessionPolicy::defaults();
            // A value outside the build's domain has nothing to select.
            if policy.select_tx_fragment_credit(value).is_err() {
                continue;
            }
            assert_eq!(
                TxQueueConf::pico_of_snapshot(&policy, &limits).fragment_credit,
                credits,
                "pico's queue under {value:?}"
            );
            assert!(
                TxQueueConf::of_snapshot(&policy, &limits).fragment_credit,
                "zenoh's queue under {value:?}"
            );
        }
    }

    /// Both queues tell the peer of a link's end with a Close as the `close-tells-peers` policy of
    /// their snapshot says, which is on unless a program states off, and nothing else of the queue
    /// moves with it. Turned red by a queue whose constructor decides the tell, or by a default
    /// that tells nothing.
    #[test]
    fn every_queue_tells_the_peer_of_a_links_end_as_its_policy_says() {
        use crate::policy::CloseTellsPeers;
        assert!(TxQueueConf::upstream().tells_its_end);
        assert!(SessionPolicy::defaults().close_tells_peers());
        let limits = SessionLimits::BUILD;
        for value in [CloseTellsPeers::On, CloseTellsPeers::Off] {
            let mut policy = SessionPolicy::defaults();
            // A value outside the build's domain has nothing to select.
            if policy.select_close_tells_peers(value).is_err() {
                continue;
            }
            for (queue, default) in [
                (TxQueueConf::of_snapshot(&policy, &limits), zenoh_queue()),
                (
                    TxQueueConf::pico_of_snapshot(&policy, &limits),
                    pico_queue(),
                ),
            ] {
                assert_eq!(queue.tells_its_end, value == CloseTellsPeers::On);
                assert_eq!(
                    TxQueueConf {
                        tells_its_end: default.tells_its_end,
                        ..queue
                    },
                    default,
                    "nothing else moves under {value:?}"
                );
            }
        }
    }

    /// zenoh's queue holds a query's replies for its `Final` whatever the snapshot says; pico's
    /// does only under the `query-replies-with-final` policy, and with the policy off sends each
    /// reply as it is made, as zenoh-pico's does. Turned red by `pico_of_snapshot` reading
    /// anything but the policy, or `of_snapshot` reading it.
    #[test]
    fn a_pico_queue_holds_replies_for_their_final_only_under_its_policy() {
        use crate::policy::QueryRepliesWithFinal;
        assert!(TxQueueConf::upstream().replies_with_final);
        assert!(zenoh_queue().replies_with_final);
        assert_eq!(
            pico_queue().replies_with_final,
            SessionPolicy::defaults().query_replies_with_final()
        );
        let limits = crate::limits::SessionLimits::BUILD;
        for (value, holds) in [
            (QueryRepliesWithFinal::On, true),
            (QueryRepliesWithFinal::Off, false),
        ] {
            let mut policy = SessionPolicy::defaults();
            // A value outside the build's domain has nothing to select.
            if policy.select_query_replies_with_final(value).is_err() {
                continue;
            }
            assert_eq!(
                TxQueueConf::pico_of_snapshot(&policy, &limits).replies_with_final,
                holds,
                "pico's queue under {value:?}"
            );
            assert!(
                TxQueueConf::of_snapshot(&policy, &limits).replies_with_final,
                "zenoh's queue under {value:?}"
            );
        }
    }

    /// Upstream's queue is the queue of a snapshot whose three queue policies are upstream's
    /// behaviour, whatever the build states for them: the policies are the snapshot's alone, and
    /// every other number is the same in both. Where the build's domain of `droppable` holds
    /// zenoh's value, upstream's queue drops a best-effort message as zenoh does. Turned red by a
    /// queue policy of the snapshot left out of the comparison, or an upstream queue that drops
    /// as pico does.
    #[test]
    fn upstreams_queue_holds_upstreams_behaviour_and_the_queues_own_numbers() {
        use crate::policy::Droppable;
        use crate::policy_binding::PolicyValue;
        let upstream = TxQueueConf::upstream();
        assert_eq!(upstream.no_progress_us, None);
        assert!(!upstream.expiry_keeps_session);
        if Droppable::DOMAIN.contains(Droppable::BestEffortOrDrop) {
            assert_eq!(upstream.droppable.get(), Droppable::BestEffortOrDrop);
        }
        assert_eq!(
            TxQueueConf {
                no_progress_us: zenoh_queue().no_progress_us,
                expiry_keeps_session: zenoh_queue().expiry_keeps_session,
                droppable: zenoh_queue().droppable,
                ..upstream
            },
            zenoh_queue()
        );
    }

    /// The two policies the queue carries are read from the snapshot it is built from, not from
    /// the build: a snapshot with both on gives the window and keeps the session, and one with
    /// both off gives neither. A build whose domain leaves a value out has nothing to select, and
    /// the case is skipped there.
    #[test]
    fn the_queue_carries_the_policies_of_the_snapshot_it_is_built_from() {
        use crate::policy::{TxExpiryKeepsSession, TxNoProgressDeadline};
        use crate::policy_binding::PolicyValue;
        let wide = !TxNoProgressDeadline::DOMAIN.is_singleton()
            && !TxExpiryKeepsSession::DOMAIN.is_singleton();
        if !wide {
            return;
        }
        let mut on = SessionPolicy::defaults();
        on.select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .expect("the domain holds both values");
        on.select_tx_expiry_keeps_session(TxExpiryKeepsSession::On)
            .expect("the domain holds both values");
        let mut off = on;
        off.select_tx_no_progress_deadline(TxNoProgressDeadline::Off)
            .expect("the domain holds both values");
        off.select_tx_expiry_keeps_session(TxExpiryKeepsSession::Off)
            .expect("the domain holds both values");
        let window = Some(crate::caps::TX_NO_PROGRESS_WINDOW_US as u64);
        for queue in [
            TxQueueConf::of_snapshot(&on, &crate::limits::SessionLimits::BUILD),
            TxQueueConf::pico_of_snapshot(&on, &crate::limits::SessionLimits::BUILD),
        ] {
            assert_eq!(queue.no_progress_us, window);
            assert!(queue.expiry_keeps_session);
        }
        for queue in [
            TxQueueConf::of_snapshot(&off, &crate::limits::SessionLimits::BUILD),
            TxQueueConf::pico_of_snapshot(&off, &crate::limits::SessionLimits::BUILD),
        ] {
            assert_eq!(queue.no_progress_us, None);
            assert!(!queue.expiry_keeps_session);
        }
        // Everything else is the queue's own, whatever the snapshot says.
        assert_eq!(
            TxQueueConf::of_snapshot(&on, &crate::limits::SessionLimits::BUILD).sizes,
            TxQueueConf::of_snapshot(&off, &crate::limits::SessionLimits::BUILD).sizes
        );
    }

    /// A build that states no `TX_NO_PROGRESS_WINDOW_US` gives the window the whole wait a
    /// blocking message has (upstream's `wait_before_close`), so a session with the policy on and
    /// no window of its own gives a message up no sooner than one with it off: a shorter stretch
    /// is a value a deployment states. A build whose domain leaves `on` out skips it.
    #[test]
    fn with_no_window_stated_the_policy_gives_a_message_up_at_the_whole_wait() {
        use crate::policy::TxNoProgressDeadline;
        if option_env!("WZ_LIMIT_TX_NO_PROGRESS_WINDOW_US").is_some() {
            return;
        }
        let mut on = SessionPolicy::defaults();
        if on
            .select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .is_err()
        {
            return;
        }
        for queue in [
            TxQueueConf::of_snapshot(&on, &SessionLimits::defaults()),
            TxQueueConf::pico_of_snapshot(&on, &SessionLimits::defaults()),
        ] {
            assert_eq!(queue.wait_before_close_us, WAIT_BEFORE_CLOSE_US);
            let window_us = SessionLimits::defaults().tx_no_progress_window_us() as u64;
            let window_us = window_us.min(WAIT_BEFORE_CLOSE_US);
            assert_eq!(queue.no_progress_us, (window_us != 0).then_some(window_us));
            assert_eq!(queue.validate(), Ok(()));
        }
    }

    /// Every queue of a build waits as the build's limits say, and so does the write of a link no
    /// session has named a wait to. A leg runs it in a build that states both. Turned red by a wait
    /// that is a number of the source beside its limit.
    #[test]
    fn every_queue_of_a_build_waits_as_its_limits_say() {
        let drop_us = crate::caps::WAIT_BEFORE_DROP_US as u64;
        let close_us = crate::caps::WAIT_BEFORE_CLOSE_US as u64;
        for (queue, waits) in [
            (TxQueueConf::upstream(), (drop_us, close_us)),
            (zenoh_queue(), (drop_us, close_us)),
            (pico_queue(), (close_us, close_us)),
        ] {
            assert_eq!(
                (queue.wait_before_drop_us, queue.wait_before_close_us),
                waits
            );
            assert_eq!(queue.validate(), Ok(()));
        }
        assert_eq!(crate::link::TxPipeline::DEFAULT.write_wait_us, close_us);
    }

    /// The queue of a session waits as its limits say, whatever the build's are, and a window of
    /// `tx-no-progress-deadline` no shorter than the total wait ends with it; the queue no session
    /// holds keeps the build's. A build that keeps the build's values alone refuses the statements.
    /// Turned red by a queue that takes a wait of the build beside its session's.
    #[test]
    fn the_queue_of_a_session_waits_as_its_limits_say() {
        use crate::policy::TxNoProgressDeadline;
        const DROP_US: u64 = 20_000;
        const CLOSE_US: u64 = 300_000;
        let mut limits = SessionLimits::defaults();
        if limits.select_wait_before_drop_us(DROP_US as usize).is_err()
            || limits
                .select_wait_before_close_us(CLOSE_US as usize)
                .is_err()
        {
            return;
        }
        let policy = SessionPolicy::defaults();
        let mut on = SessionPolicy::defaults();
        let windowed = on
            .select_tx_no_progress_deadline(TxNoProgressDeadline::On)
            .is_ok();
        for (queue_of, drop_us) in [
            (
                TxQueueConf::of_snapshot as fn(&SessionPolicy, &SessionLimits) -> TxQueueConf,
                DROP_US,
            ),
            (TxQueueConf::pico_of_snapshot, CLOSE_US),
        ] {
            let queue = queue_of(&policy, &limits);
            assert_eq!(
                (queue.wait_before_drop_us, queue.wait_before_close_us),
                (drop_us, CLOSE_US)
            );
            if windowed {
                let queue = queue_of(&on, &limits);
                let window_us = limits.tx_no_progress_window_us() as u64;
                assert_eq!(queue.no_progress_us, Some(window_us.min(CLOSE_US)));
                assert_eq!(queue.validate(), Ok(()));
            }
        }
        assert_eq!(
            TxQueueConf::upstream().wait_before_close_us,
            WAIT_BEFORE_CLOSE_US,
            "CONTROL"
        );
    }

    /// `PICO_TX_QUEUE_SIZE` with nothing stated: the pico queue holds the build's size for every
    /// priority, the queue it held while it read the build's constant.
    #[test]
    fn pico_tx_queue_size_with_nothing_stated_holds_the_builds_value() {
        let queue =
            TxQueueConf::pico_of_snapshot(&SessionPolicy::defaults(), &SessionLimits::defaults());
        let size = crate::caps::PICO_TX_QUEUE_SIZE.clamp(
            crate::link::TxQueueShape::MIN_SIZE,
            crate::link::TxQueueShape::MAX_SIZE,
        );
        assert!(queue.sizes.iter().all(|&s| s == size));
        assert_eq!(queue, pico_queue());
    }

    /// `PICO_TX_QUEUE_SIZE` stated: the pico queue holds the stated size for every priority, and
    /// nothing else of the queue moves with it. A build that keeps the build's value alone refuses
    /// the statement itself.
    #[test]
    fn pico_tx_queue_size_stated_is_the_size_the_queue_holds() {
        let build = crate::caps::PICO_TX_QUEUE_SIZE;
        let other = if build > 1 { build - 1 } else { build + 1 };
        let mut limits = SessionLimits::defaults();
        if let Err(refused) = limits.select_pico_tx_queue_size(other) {
            assert!(refused.domain.is_singleton(), "{other} is inside 1..=16");
            assert_eq!(limits, SessionLimits::defaults());
            return;
        }
        let queue = TxQueueConf::pico_of_snapshot(&SessionPolicy::defaults(), &limits);
        assert!(queue.sizes.iter().all(|&s| s == other));
        assert_eq!(
            TxQueueConf {
                sizes: pico_queue().sizes,
                ..queue
            },
            pico_queue()
        );
    }

    /// The pico ABI's queue is the declared `PICO_TX_QUEUE_SIZE` for every priority, upstream's
    /// range holds it, and every other configuration keeps upstream's default of two.
    #[test]
    fn the_pico_queue_is_the_declared_size_and_the_rest_keep_upstreams_default() {
        let pico = pico_queue();
        let size = crate::caps::PICO_TX_QUEUE_SIZE.clamp(
            crate::link::TxQueueShape::MIN_SIZE,
            crate::link::TxQueueShape::MAX_SIZE,
        );
        assert!(pico.sizes.iter().all(|&s| s == size));
        assert_eq!(pico.validate(), Ok(()));
        assert!(zenoh_queue()
            .sizes
            .iter()
            .all(|&s| s == crate::link::TxQueueShape::DEFAULT_SIZE));
    }

    /// The window is held against the total wait: none, zero and past-the-total are refused,
    /// and one as long as the total, and one microsecond, are not.
    #[test]
    fn a_window_is_refused_when_it_is_zero_or_longer_than_the_total_wait() {
        assert_eq!(conf(None).validate(), Ok(()));
        assert_eq!(conf(Some(1)).validate(), Ok(()));
        assert_eq!(conf(Some(WAIT_BEFORE_CLOSE_US)).validate(), Ok(()));
        let refused = |window_us| {
            Err(TxQueueConfError::NoProgressWindow {
                window_us,
                total_us: WAIT_BEFORE_CLOSE_US,
            })
        };
        assert_eq!(conf(Some(0)).validate(), refused(0));
        assert_eq!(
            conf(Some(WAIT_BEFORE_CLOSE_US + 1)).validate(),
            refused(WAIT_BEFORE_CLOSE_US + 1)
        );
    }

    /// The total wait the window is held against is the configured one, not the default.
    #[test]
    fn the_window_is_held_against_the_configured_total_wait() {
        let tight = TxQueueConf {
            wait_before_close_us: 500,
            no_progress_us: Some(501),
            ..zenoh_queue()
        };
        assert_eq!(
            tight.validate(),
            Err(TxQueueConfError::NoProgressWindow {
                window_us: 501,
                total_us: 500
            })
        );
    }

    /// A queue size outside the range is still refused, now as a variant of the error.
    #[test]
    fn a_size_out_of_range_is_still_refused() {
        let mut sizes = zenoh_queue().sizes;
        sizes[0] = 0;
        let bad = TxQueueConf {
            sizes,
            ..zenoh_queue()
        };
        assert!(matches!(
            bad.validate(),
            Err(TxQueueConfError::SizeOutOfRange(_))
        ));
    }
}

// `SessionInitParams` carries no test-only methods. The deterministic
// fixture builder (formerly `for_test`) lives in the
// `wz-runtime-tokio-test-support` sibling crate (R71) so production
// builds carry no test-only code path. `SessionInitParams`
// intentionally has no `Default` impl — production callers MUST source
// every field from `deploy.yaml` (or another configured source), and
// the fixture stays behind the test-support crate boundary.

#[cfg(test)]
mod cookie_key_tests {
    use super::CookieKey;
    use crate::entropy::{EntropySource, EntropyUnavailable};

    /// A source that answers nothing, and counts how often it was asked.
    struct Dry(usize);

    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            self.0 += 1;
            Err(EntropyUnavailable)
        }
    }

    /// A session machine with the accepting role draws its key, so a dry source refuses it, and
    /// a cookie minted under the key is one it reads back while bytes it never signed are not.
    /// Turned red by a draw that holds no key where an acceptor signs with it.
    #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
    #[test]
    fn an_accepting_build_draws_its_key_and_reads_only_what_it_minted() {
        use crate::accept_cookie::{encode_accept_cookie_into, AcceptCookieView};
        use crate::accept_state::NegotiatedExtensions;
        use crate::signing_key::SigningKey;

        let mut dry = Dry(0);
        assert_eq!(CookieKey::draw(&mut dry).err(), Some(EntropyUnavailable));
        assert_eq!(dry.0, 1, "the draw asked the source");

        let key = CookieKey::from(SigningKey::from_slice(&[7u8; 32]).expect("a key of 32 bytes"));
        let view = AcceptCookieView {
            peer_zid: &[0x51, 0x52],
            peer_whatami: 1,
            sn_res: 0x0a,
            batch_size: 1024,
            nonce: 0x0123_4567,
            negotiated: NegotiatedExtensions::default(),
            multilink: None,
        };
        let mut out = [0u8; 256];
        let minted =
            encode_accept_cookie_into(key.signing_key(), &view, &mut out).expect("the cookie fits");
        let carried = key.decode(minted).expect("a cookie this key minted");
        assert_eq!(carried.nonce, view.nonce);
        assert!(key.decode(&[0u8; 40]).is_none(), "bytes it never signed");
    }

    /// A session machine without the accepting role holds no key: it draws nothing, so a dry
    /// source does not refuse it, it keeps no byte of a key it is handed, and no cookie verifies
    /// under it. Turned red by a key drawn or kept where nothing signs with it.
    #[cfg(not(feature = "session-unicast-accept"))]
    #[test]
    fn a_build_without_the_accepting_role_holds_and_draws_no_key() {
        use crate::signing_key::SigningKey;

        let mut dry = Dry(0);
        let key = CookieKey::draw(&mut dry).expect("nothing is drawn, so nothing refuses");
        assert_eq!(dry.0, 0, "the source was not asked");
        assert_eq!(
            core::mem::size_of::<CookieKey>(),
            0,
            "no byte of a key is kept"
        );
        let handed =
            CookieKey::from(SigningKey::from_slice(&[7u8; 32]).expect("a key of 32 bytes"));
        // A build that reads cookies at all (`accept-cookie`) verifies none under either key.
        #[cfg(feature = "accept-cookie")]
        {
            assert!(key.decode(&[0u8; 40]).is_none());
            assert!(
                handed.decode(&[7u8; 40]).is_none(),
                "a key handed in is not kept"
            );
        }
        #[cfg(not(feature = "accept-cookie"))]
        let _ = (key, handed);
    }

    /// The SHA-256 a drawn key's MACs are built on, counted: `sha2`'s, each call added up.
    static HASHED: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    fn counted_sha256_two(head: &[u8], tail: &[u8]) -> [u8; 32] {
        HASHED.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        crate::signing_key::sha256_two(head, tail)
    }

    /// A source that fills every byte with one value.
    struct Ones;

    impl EntropySource for Ones {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            buf.fill(1);
            Ok(())
        }
    }

    /// An acceptor's key drawn with a hash of the image's MACs by that one, and a dry source
    /// still refuses the draw. Turned red by a draw that keys its MACs with any other hash.
    #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
    #[test]
    fn an_accepting_build_macs_by_the_hash_its_key_is_drawn_with() {
        use crate::signing_key::cookie_payload_tag;

        let mut dry = Dry(0);
        assert_eq!(
            CookieKey::draw_hashed_by(&mut dry, counted_sha256_two).err(),
            Some(EntropyUnavailable)
        );
        let key = CookieKey::draw_hashed_by(&mut Ones, counted_sha256_two).expect("a filled draw");
        let soft = CookieKey::draw(&mut Ones).expect("a filled draw");
        let before = HASHED.load(core::sync::atomic::Ordering::SeqCst);
        let tag = cookie_payload_tag(key.signing_key(), b"probe");
        assert_eq!(
            HASHED.load(core::sync::atomic::Ordering::SeqCst) - before,
            2
        );
        assert_eq!(tag, cookie_payload_tag(soft.signing_key(), b"probe"));
    }

    /// A build that mints no cookie draws nothing and hashes nothing, whatever hash it is handed.
    /// Turned red by a draw that asks the source, or hashes, where nothing signs.
    #[cfg(not(all(feature = "session-unicast-accept", feature = "accept-cookie")))]
    #[test]
    fn a_build_that_mints_no_cookie_draws_nothing_for_a_hash() {
        let mut dry = Dry(0);
        let before = HASHED.load(core::sync::atomic::Ordering::SeqCst);
        let _key = CookieKey::draw_hashed_by(&mut dry, counted_sha256_two)
            .expect("nothing is drawn, so nothing refuses");
        assert_eq!(dry.0, 0, "the source was not asked");
        assert_eq!(HASHED.load(core::sync::atomic::Ordering::SeqCst), before);
        let _ = Ones;
    }

    /// An acceptor without its stateless form (`accept-cookie`, off in the zenoh-pico preset)
    /// holds each accept itself and mints no cookie, so it holds no key either: it draws nothing,
    /// a dry source does not refuse it, and it keeps no byte of a key it is handed. Turned red by a
    /// key drawn or kept by an acceptor that signs nothing with it.
    #[cfg(all(feature = "session-unicast-accept", not(feature = "accept-cookie")))]
    #[test]
    fn an_acceptor_that_mints_no_cookie_holds_and_draws_no_key() {
        use crate::signing_key::SigningKey;

        let mut dry = Dry(0);
        let _key = CookieKey::draw(&mut dry).expect("nothing is drawn, so nothing refuses");
        assert_eq!(dry.0, 0, "the source was not asked");
        assert_eq!(
            core::mem::size_of::<CookieKey>(),
            0,
            "no byte of a key is kept"
        );
        let _handed =
            CookieKey::from(SigningKey::from_slice(&[7u8; 32]).expect("a key of 32 bytes"));
    }
}
