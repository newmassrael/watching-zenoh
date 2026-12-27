// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311oa — transport-neutral byte-stream link machinery.
//!
//! The single source of truth for "a byte stream + the Zenoh streamed-link
//! [`StreamEnvelope`] framing -> the session FSM's read/write drivers". Every
//! byte-stream transport whose wire framing is the StreamEnvelope length
//! prefix instantiates these SAME pieces, differing ONLY in the concrete
//! stream type:
//! - [`crate::link_pipeline`] (TCP) — `OwnedReadHalf` / `OwnedWriteHalf` from
//!   `TcpStream::into_split`;
//! - [`crate::tls_pipeline`] (TLS) — `ReadHalf` / `WriteHalf` of a
//!   `tokio_rustls::TlsStream<TcpStream>` from `tokio::io::split`.
//!
//! Extracted here (R311oa session review) so the read-driver logic is written
//! ONCE: a TLS link frames identically to a TCP link, so a separate
//! `TlsReadDriver` struct with a byte-for-byte copy of `TcpReadDriver`'s
//! `LinkDriver` impl would be a DRY/SSOT violation (contrast serial, whose
//! COBS framing genuinely differs and so keeps its own driver). The generic
//! [`StreamReadDriver<R>`] + per-transport type aliases give each transport a
//! readable name (`TcpReadDriver` / `TlsReadDriver`) over one impl.
//!
//! Datagram transports (UDP) do NOT use this module: a datagram preserves
//! message boundaries, so there is no length-prefix framing — `udp_pipeline`
//! carries its own boundary-as-frame drivers.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use wz_codecs::stream_envelope::StreamEnvelope;

use crate::frame_arena::{link_arena, link_arena_settler, LinkArena, LinkArenaSettler, LinkFrame};
use crate::writer_queue::{OutboundQueue, OutboundTx};
use crate::{poll_framed, LinkDriver, LinkEvent, ReadState, Reliability, TxFrame};
use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::link::KeptLinkEnds;
use wz_session_core::link::LinkSubject;
use wz_session_core::link::LostCause;
use wz_session_core::link::{LinkDropCause, LinkSendOutcome, TxSlot, TxSlotGrant};
use wz_session_core::qos::Priority;

/// Inbound read half of a split byte-stream link — owns the read half `R`
/// (any `AsyncRead`) and impls [`LinkDriver`] with `poll_event` reading one
/// [`StreamEnvelope`] frame via the shared `crate::poll_framed` state
/// machine. The send/open/close methods are no-ops: the inbound side never
/// emits — the FSM's outbound path is the sibling [`StreamWriteDriver`].
///
/// Generic over the stream half so the framing impl is written once;
/// [`crate::link_pipeline::TcpReadDriver`] and
/// [`crate::tls_pipeline::TlsReadDriver`] are type aliases that pin `R`.
pub struct StreamReadDriver<R> {
    reader: R,
    read_state: ReadState<LinkFrame>,
    /// R2740 — this link's RX buffers. See the field of the same name on
    /// [`crate::TcpDriver`]: the arena is per-link because upstream's is, built
    /// inside the read task from that link's own dimensions.
    ///
    /// R2742 — WHICH arena is [`crate::frame_arena::LinkArena`]'s to say. This
    /// driver has nine `wire_*` constructors and none of them has an opinion
    /// about RX buffering, which is the same reason the field is built here
    /// rather than taken as an argument.
    arena: LinkArena,
    /// transport-lowlatency — shared with the sibling [`writer_task`] and flipped
    /// true by the lowlatency open helper at Established (only when the session
    /// negotiated lowlatency). While true, the streamed length prefix read is the
    /// 4-byte LE u32 zenoh lowlatency form (`unicast/lowlatency/link.rs`), not the
    /// 2-byte u16 batch form; false (the default) keeps the universal u16 prefix,
    /// so a non-lowlatency link and the handshake frames of a lowlatency link read
    /// byte-identically to before.
    lowlatency: Arc<AtomicBool>,
    /// R2608 — `close_link_on_expiration`, as the READ half can actually
    /// observe it. `None` on every link that did not ask for the key, which is
    /// every link today except a `tls/...` one whose locator armed it.
    ///
    /// WHY A SIGNAL AND NOT A FLAG: [`Self::poll_event`] awaits the read, so an
    /// idle driver is PARKED inside it. A bool would not be looked at again
    /// until bytes arrived — which, for a peer that has gone silent behind an
    /// expired certificate, may be never. The read therefore has to be RACED,
    /// which is the shape upstream uses for its own tls expiry
    /// (`io/zenoh-link-commons/src/tls.rs` @ `pub mod expiration {`).
    ///
    /// WHY NOT THE QUIC SHORTCUT: quic arms by cloning the `quinn::Connection`
    /// and closing it, needing nothing here. That works because the connection
    /// is a cheap cloneable handle; a stream link is `split` into halves that
    /// leave no such handle behind, so the signal has to reach the half that is
    /// waiting. The quic comment saying wz "already carries the signal" is true
    /// of quic and only of quic.
    expiry: Option<Arc<ExpirySignal>>,
    /// What this link has taken off the wire, counted for the link's outbound queue
    /// ([`Self::hearing`]); `None` on a link whose queue does not ask.
    hearing: Option<crate::writer_queue::LinkHearing>,
}

/// R2608 — the one-shot "this link's certificate chain has expired" signal,
/// shared between the arming task and the read half it must interrupt.
///
/// `fired` is checked BEFORE the race and the `Notify` is what wakes a parked
/// read. Both are needed: a signal that fired while the driver was between
/// polls would be missed by the notify alone, and the bool alone cannot wake a
/// parked read. `notify_waiters` is deliberately not used for that first
/// reason — the permit-storing `notify_one` plus the pre-check is what makes
/// the ordering irrelevant.
#[derive(Debug, Default)]
pub struct ExpirySignal {
    fired: AtomicBool,
    notify: tokio::sync::Notify,
}

impl ExpirySignal {
    /// Fire the signal. Idempotent: the link is lost once.
    pub fn fire(&self) {
        self.fired.store(true, Ordering::Release);
        self.notify.notify_one();
    }

    fn has_fired(&self) -> bool {
        self.fired.load(Ordering::Acquire)
    }
}

/// R2600 — the longest single sleep an expiry watcher takes, mirroring
/// upstream's own cap
/// (`io/zenoh-link-commons/src/tls.rs` @ `const MAX_SLEEP_DURATION: tokio::time::Duration = tokio::time::Duration::from_secs(600);`).
///
/// NOT a precision limit: the loop re-reads the clock each pass and its LAST
/// sleep is exactly the remaining time, so the fire lands on the expiry
/// instant. The cap exists because one enormous sleep is the unsound shape, and
/// because re-reading the wall clock is what lets a machine whose time jumped
/// forward notice.
///
/// The quic arm carries `transport-unicast` because the CONSUMER does.
/// `quic_pipeline::arm_expiry_close` is gated `all(transport-link-quic,
/// transport-unicast)`, so a `--no-default-features --features
/// transport-link-quic` build compiled this constant and `sleep_until_unix`
/// with no caller left, and Layer C1ac died at `-D dead-code` (hosted run
/// 34891263159). The union-of-consumers rule below is unchanged; what had been
/// copied here was one half of a consumer gate that is a CONJUNCTION.
#[cfg(any(
    all(feature = "transport-link-quic", feature = "transport-unicast"),
    feature = "transport-link-tls"
))]
const EXPIRY_MAX_SLEEP: std::time::Duration = std::time::Duration::from_secs(600);

/// R2600, moved here by R2608 — sleep until `deadline` (Unix seconds),
/// re-reading the wall clock.
///
/// It lived in `quic_pipeline` behind the quic gate until tls needed the same
/// loop. Copying it would have put the same clock reasoning in two files, which
/// is the shape that drifts the day either moves; the gate is therefore the
/// UNION of its consumers, which is open-debt 730's rule applied before the
/// second consumer rather than after.
#[cfg(any(
    all(feature = "transport-link-quic", feature = "transport-unicast"),
    feature = "transport-link-tls"
))]
pub(crate) async fn sleep_until_unix(deadline: i64) {
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(i64::MAX);
        if deadline <= now {
            return;
        }
        let remaining = std::time::Duration::from_secs((deadline - now) as u64);
        tokio::time::sleep(remaining.min(EXPIRY_MAX_SLEEP)).await;
    }
}

/// R2608 — the earliest `not_after` across a peer's certificate chain, as Unix
/// seconds, or `None` when there is no chain to expire.
///
/// The FOLD is `min`, not the leaf's own validity, because upstream folds the
/// whole chain
/// (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub fn get_cert_chain_expiration(conn: &quinn::Connection) -> ZResult<Option<OffsetDateTime>> {`):
/// an intermediate CA that expires first governs, and reading only the leaf
/// would keep a link alive that upstream drops.
///
/// `None` for an absent or unparseable chain is deliberate and matches
/// upstream: an absent chain is not an immediate expiry.
#[cfg(feature = "transport-link-tls")]
pub(crate) fn peer_chain_deadline(
    chain: Option<&[tokio_rustls::rustls::pki_types::CertificateDer<'_>]>,
) -> Option<i64> {
    use x509_parser::prelude::{FromDer, X509Certificate};

    chain?
        .iter()
        .filter_map(|cert| {
            X509Certificate::from_der(cert.as_ref())
                .ok()
                .map(|(_, parsed)| parsed.validity().not_after.timestamp())
        })
        .min()
}

/// R2698 — the COMMON NAME on the peer's LEAF certificate, or `None`.
///
/// The sibling of [`peer_chain_deadline`] above, over the same chain and the
/// same parser, and it answers the ACL's fifth subject axis
/// (`AclRule::governs_cert_common_name`).
///
/// It mirrors upstream exactly, and each of the three differences from its
/// sibling is upstream's rather than a choice made here
/// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `fn get_client_cert_common_name`):
///
/// * THE LEAF ONLY — `client_certs[0]`, where the deadline folds the WHOLE
///   chain with `min`. The two are asking different questions: an expiry is a
///   property of the chain (any expired link in it ends the connection), an
///   identity is a property of the peer.
/// * THE FIRST COMMON NAME — `iter_common_name().next()`, where a subject may
///   carry several. Upstream takes the first and so does this.
/// * ABSENT IS ABSENT — no chain, an unparsable leaf, a subject with no common
///   name, or a common name that is not UTF-8 all answer `Ok(None)`, which is
///   the single answer upstream's `auth_value: Option<String>` can carry.
///
/// A name longer than a link keeps (`caps::LINK_COMMON_NAME_BYTES`) is refused
/// (`DialedLink::holding_its_peer_name` refuses the link for it), which
/// upstream, holding the name on the heap, does not do.
///
/// ⚠ The `#[cfg]` is its CALLER's, matching the sibling above: `tokio_rustls`
/// and `x509_parser` are `transport-link-tls` dependencies, so an ungated copy
/// does not merely become dead code — it fails to RESOLVE in a build without
/// the feature. The workspace check caught exactly that, which is the third
/// time this crate has been bitten by a helper written with a wider gate than
/// the site that calls it.
#[cfg(feature = "transport-link-tls")]
pub(crate) fn peer_chain_common_name(
    chain: Option<&[tokio_rustls::rustls::pki_types::CertificateDer<'_>]>,
) -> Result<
    Option<wz_session_core::credential_identity::CommonName>,
    wz_session_core::credential_identity::CommonNameRefused,
> {
    leaf_common_name(chain.and_then(<[_]>::first).map(AsRef::as_ref))
}

/// The first common name of a leaf certificate's subject, read as upstream reads
/// it, held whole: `Ok(None)` for no leaf, an unparsable one, no common name, or
/// one that is not UTF-8, and refused when longer than a link keeps. Shared by
/// the TLS and QUIC links.
#[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
pub(crate) fn leaf_common_name(
    leaf: Option<&[u8]>,
) -> Result<
    Option<wz_session_core::credential_identity::CommonName>,
    wz_session_core::credential_identity::CommonNameRefused,
> {
    use x509_parser::prelude::{FromDer, X509Certificate};

    let Some((_, parsed)) = leaf.and_then(|leaf| X509Certificate::from_der(leaf).ok()) else {
        return Ok(None);
    };
    // The FIELD, as upstream reads it (`cert.subject`), not the `subject()`
    // accessor: the accessor hands back a value whose borrow dies with the
    // statement, so an iterator over it cannot outlive the expression. Measured
    // — the first draft used the accessor and the borrow checker refused it.
    let Some(common_name) = parsed
        .subject
        .iter_common_name()
        .next()
        .and_then(|cn| cn.as_str().ok())
    else {
        return Ok(None);
    };
    wz_session_core::credential_identity::held_common_name(common_name).map(Some)
}

/// The zid the public key of the peer's LEAF certificate names, or `None`
/// (decision D1 of `docs/session-lifecycle-intent.md`).
///
/// The sibling of [`peer_chain_common_name`] over the same chain, parser and
/// leaf, and gated by its caller the same way. The hash is taken over the
/// leaf's `SubjectPublicKeyInfo` exactly as the certificate encodes it
/// (`raw` is the whole DER TLV), which is the form the public-key auth method
/// hashes its key in, so one key names one zid in either credential.
///
/// No chain, an empty chain or an unparsable leaf all answer `None`: there is
/// then no key the peer signed with, and so nothing it proved.
#[cfg(feature = "transport-link-tls")]
pub(crate) fn peer_chain_credential_zid(
    chain: Option<&[tokio_rustls::rustls::pki_types::CertificateDer<'_>]>,
) -> Option<[u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES]> {
    use x509_parser::prelude::{FromDer, X509Certificate};

    let leaf = chain?.first()?;
    let (_, parsed) = X509Certificate::from_der(leaf.as_ref()).ok()?;
    Some(wz_session_core::credential_identity::zid_from_spki_der(
        parsed.tbs_certificate.subject_pki.raw,
    ))
}

impl<R: AsyncRead + Unpin> StreamReadDriver<R> {
    // `pub(crate)` so each transport's `wire_*` constructs it over its own split
    // read half; the type is transport-neutral. `lowlatency` is the flag the
    // lowlatency open helper flips at Established (the TCP dial/accept path
    // threads a shared one; every non-lowlatency stream link passes a fresh
    // always-false flag, keeping the universal u16 prefix).
    pub(crate) fn new(reader: R, lowlatency: Arc<AtomicBool>, rx_buffer_size: usize) -> Self {
        // The arena is built HERE from the size the link's session reads
        // (`transport/link/rx/buffer_size`), mirroring upstream's
        // `rx_task_non_uring`, which constructs its own pool from the link it
        // was handed and the manager's configured size.
        Self::with_arena(reader, lowlatency, link_arena(rx_buffer_size))
    }

    /// R2742 — the same driver over an arena the CALLER owns.
    ///
    /// [`Self::new`] is this with [`link_arena`]'s answer, and the split is
    /// what makes the RX buffering decision reachable from outside: under
    /// `runtime-zero-copy` the default arena is a handle on the NODE's slot
    /// table, and a caller that owns a node — or a witness that must observe
    /// one table without the rest of the process drawing from it — needs a way
    /// to say which table. Nothing in the tree passes a node handle yet, which
    /// is why `new` still answers for the nine `wire_*` sites.
    pub(crate) fn with_arena(reader: R, lowlatency: Arc<AtomicBool>, arena: LinkArena) -> Self {
        Self {
            reader,
            read_state: ReadState::Idle,
            lowlatency,
            expiry: None,
            hearing: None,
            arena,
        }
    }

    /// The buffers this link's RX pool holds while no frame is held: the count
    /// its session's `transport/link/rx/buffer_size` sized it to with the link's
    /// negotiated batch, and none before the session has settled that batch. Only the
    /// recycling arena pools per link; the pooled arm shares the node's table.
    #[cfg(not(feature = "runtime-zero-copy"))]
    pub fn pooled_rx_buffers(&self) -> usize {
        self.arena.free_buffers()
    }

    /// This link, counting each frame it reads in `hearing`, which its outbound queue reads
    /// ([`crate::writer_queue::OutboundTx::set_hearing`]).
    pub(crate) fn hearing(mut self, hearing: crate::writer_queue::LinkHearing) -> Self {
        self.hearing = Some(hearing);
        self
    }

    /// What settles this link's RX pool with the batch its handshake negotiates: handed to
    /// the link's write half ([`StreamWriteDriver::settling_rx`]), which the session gives
    /// that batch at Established.
    pub(crate) fn rx_settler(&self) -> LinkArenaSettler {
        link_arena_settler(&self.arena)
    }

    /// R2608 — arm `close_link_on_expiration` on this read half. Called by the
    /// pipeline that knows the peer's chain, which is the only place that can:
    /// the certificate is readable from the rustls connection BEFORE the stream
    /// is split, and not after.
    ///
    /// Gated on its ONE consumer's feature rather than left open. Ungated it is
    /// dead code in every build without the tls link — which the workspace
    /// type-check runs at DEFAULT features and reds under `-D warnings`. That
    /// is open-debt 730's class (a gate wider than its consumers this time,
    /// the mirror of the narrower case), and it was caught here by the gate
    /// rather than on hosted.
    #[cfg(feature = "transport-link-tls")]
    pub(crate) fn set_expiry(&mut self, signal: Arc<ExpirySignal>) {
        self.expiry = Some(signal);
    }

    /// Whether `close_link_on_expiration` was armed on this read half. The
    /// pipeline decides it when it wires the link, and nothing else loses a link
    /// to its peer's expiry, so a caller that needs a link to outlive that
    /// expiry reads the decision here instead of watching the link past it.
    ///
    /// Gated with `set_expiry`, the only writer of what it reads.
    #[cfg(feature = "transport-link-tls")]
    pub fn expiry_armed(&self) -> bool {
        self.expiry.is_some()
    }
}

impl<R: AsyncRead + Unpin> LinkDriver for StreamReadDriver<R> {
    async fn open(&mut self) -> io::Result<()> {
        // The stream is already connected (split from a live stream); open is
        // unconditionally Ok.
        Ok(())
    }

    async fn send(&mut self, _frame: &TxFrame<'_>, _reliability: Reliability) -> io::Result<()> {
        // The read half never sends — outbound goes via StreamWriteDriver.
        // Surface NotConnected so an accidental call fails loud rather than
        // silently dropping the frame.
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "StreamReadDriver does not send; outbound goes via StreamWriteDriver",
        ))
    }

    async fn close(&mut self) -> io::Result<()> {
        // The read half drops independently of the write half; no explicit
        // shutdown needed (the writer task shuts the write half on channel close).
        Ok(())
    }

    async fn poll_event(&mut self) -> LinkEvent {
        let event = self.read_event().await;
        if let (LinkEvent::Rx(_), Some(hearing)) = (&event, &self.hearing) {
            hearing.heard();
        }
        event
    }
}

impl<R: AsyncRead + Unpin> StreamReadDriver<R> {
    /// The next event of the link's read half: a frame, or the link's end.
    async fn read_event(&mut self) -> LinkEvent {
        // Destructured so the read future and the signal borrow disjoint
        // fields; `select!` over `&mut self` twice would not compile.
        let Self {
            reader,
            read_state,
            lowlatency,
            expiry,
            arena,
            ..
        } = self;
        let lowlatency = lowlatency.load(Ordering::Acquire);
        let Some(signal) = expiry.as_ref() else {
            return poll_framed(read_state, reader, lowlatency, arena).await;
        };
        // Checked BEFORE the race: a signal that fired while this driver was
        // between polls has no waiter to notify, and would otherwise be missed
        // until the next byte — which for an expired peer may never come.
        if signal.has_fired() {
            return LinkEvent::Lost {
                cause: LostCause::CertificateExpired,
            };
        }
        tokio::select! {
            event = poll_framed(read_state, reader, lowlatency, arena) => event,
            () = signal.notify.notified() => LinkEvent::Lost {
                cause: LostCause::CertificateExpired,
            },
        }
    }
}

impl StreamReadDriver<crate::link_pipeline::TcpRead> {
    /// Give the link's read to a thread of its own (`crate::face_pump::StreamLink::with_held`):
    /// its socket, a duplicate of the descriptor, and the bytes this driver read past the last
    /// unit it handed, which a handshake's read can hold. A link this driver reads in a way that
    /// thread's link does not is kept here (`None`): a lowlatency prefix, a hearing the writer
    /// reads, a certificate's expiry raced against the read; so is one whose descriptor cannot be
    /// duplicated. The driver is left holding the socket it read and none of the bytes
    /// it held: it is not polled again, and is let go of with the session.
    // TCP-TUNING-NOT-A-LINK: a second descriptor of the link's own socket, made by
    // `TcpRead::std_stream` and read by the thread the link's read is handed to. It carries
    // TCP_NODELAY and the buffer sizes the link's dial or accept set, because they belong to the
    // socket, and it is no link of its own.
    #[cfg(unix)]
    pub fn hand_over(&mut self) -> Option<(std::net::TcpStream, Vec<u8>)> {
        if self.lowlatency.load(Ordering::Acquire)
            || self.hearing.is_some()
            || self.expiry.is_some()
        {
            return None;
        }
        let stream = self.reader.std_stream().ok()?;
        let held = core::mem::take(&mut self.read_state).held().to_vec();
        Some((stream, held))
    }

    /// Give the socket to the reactor of the runtime the caller runs in
    /// ([`crate::link_pipeline::TcpRead::rebind_to_current_runtime`]), for a driver whose reads
    /// are polled by a thread that has a reactor of its own. A refusal is logged and the driver
    /// keeps reading as it did.
    #[cfg(unix)]
    pub fn rebind_to_current_runtime(&mut self) {
        if let Err(e) = self.reader.rebind_to_current_runtime() {
            log::warn!("wz-runtime-tokio: could not register a link's socket with this thread's reactor ({e}); reads keep their old wake-up");
        }
    }
}

/// Outbound write half of a split byte-stream link — holds an
/// [`OutboundTx`] (R2919: priority lanes) whose receiver is owned by the
/// [`writer_task`]. Impls [`BoxedLinkDriver`] so the FSM's
/// `Arc<dyn BoxedLinkDriver>` slot is satisfied with a NON-blocking enqueue:
/// the sync script-action handlers fire from inside a future the same runtime
/// is driving, where a nested `block_on` would trip the "Cannot start a
/// runtime from within a runtime" reentrancy check. The channel decouples that
/// sync-from-async boundary cleanly.
///
/// Transport-neutral (a plain channel sender with a u16-prefix oversize guard,
/// carrying no per-transport state), so TCP and TLS share the one type.
pub struct StreamWriteDriver {
    tx: OutboundTx,
    /// transport-lowlatency — flipped true by the lowlatency open helper at
    /// Established (a fresh always-false flag for every non-lowlatency link).
    /// While true, [`Self::send_blocking`] frames with the 4-byte LE u32 zenoh
    /// lowlatency prefix (`unicast/lowlatency/link.rs`); false keeps the universal
    /// 2-byte u16 [`StreamEnvelope`] batch prefix. The framing is decided HERE, at
    /// enqueue time (synchronous with the FSM's emit), NOT in the async
    /// [`writer_task`] — so a handshake frame enqueued while the flag is still
    /// false is framed u16 even if the writer drains it after the flip, closing
    /// the enqueue-vs-dequeue race a dequeue-time flag read would open.
    lowlatency: Arc<AtomicBool>,
    /// R311y453 — the §5.16 link-derived subject: this stream's scheme and the
    /// NICs its local address sits on. The type is deliberately transport-NEUTRAL
    /// (see above), so it can infer neither: six pipelines build it — tcp, tls,
    /// quic, unixsock, unixpipe and vsock — and each is the only place that knows
    /// its scheme AND whether it even has an IP address to resolve. Threaded
    /// through the constructor rather than guessed, so a new stream pipeline must
    /// state its subject to compile.
    subject: LinkSubject,
    /// R311y473 — this link's `{src,dst}` locator pair for the adminspace's
    /// per-link view. Threaded through the constructor for the SAME reason
    /// `subject` is: this type is transport-NEUTRAL and so can name neither its
    /// scheme nor its socket, while each of the six constructing pipelines can
    /// name both. `None` when the pipeline could not read one of the two ends —
    /// the admin host still emits the link (the COUNT stays truthful), with the
    /// ends left blank rather than guessed.
    endpoints: Option<KeptLinkEnds>,
    /// ARCHITECTURE section 9.1 — the frame buffers this link has LENT the
    /// session and not yet taken back (`BoxedLinkDriver::tx_slot_acquire`).
    lent: Mutex<LentFrames>,
    /// R3239 — the queue keeps its frames in the link's transmit pool, read
    /// once at construction (a queue does not change kind).
    #[cfg(feature = "runtime-zero-copy")]
    pooled: bool,
    /// The link's read half's pool, settled with the negotiated batch when the session
    /// shapes this half at Established ([`Self::settling_rx`]). `None` for a write half
    /// with no read half of its own to settle.
    rx_settler: Option<LinkArenaSettler>,
    /// The TCP connection the link runs over ([`Self::over_tcp`]), read by the constructing
    /// pipeline off its socket; `None` for a link over none.
    tcp: Option<wz_session_core::session_init_params::TcpConnection>,
}

/// The buffers lent for outbound frames, by slot number: an occupied entry is a
/// buffer the session is encoding into, and a free number is reused.
#[derive(Default)]
struct LentFrames {
    slots: Vec<Option<Lent>>,
    free: Vec<u32>,
}

/// One lent buffer: a vector of the heap queue's spare list with the priority it was lent
/// for, whose lane it goes back to when the lend is abandoned (open-debt item 952), or
/// (R3239) a part of a slot of the link's transmit pool.
enum Lent {
    Heap(Vec<u8>, Priority),
    #[cfg(feature = "runtime-zero-copy")]
    Slot(crate::writer_queue::TxLend),
}

/// The outbound queue a stream link's write half and its [`writer_task`] share,
/// and the one every stream pipeline builds its write half over.
///
/// R3239 — under `runtime-zero-copy` the queue owns the link's transmit pool
/// (`crate::writer_queue::outbound_channel_pooled`), so every outbound byte of the
/// link lies in a pool slot from the lend to the end of the write and the
/// transmit path allocates nothing per frame; without it, the heap queue and its
/// small spare list, as before.
pub fn stream_outbound_channel() -> (OutboundTx, crate::writer_queue::OutboundRx) {
    #[cfg(feature = "runtime-zero-copy")]
    {
        crate::writer_queue::outbound_channel_pooled()
    }
    #[cfg(not(feature = "runtime-zero-copy"))]
    {
        crate::writer_queue::outbound_channel()
    }
}

/// A duplicate of a TCP stream's socket that a sender writes through without waiting
/// ([`crate::writer_queue::InlineWrite`]). A duplicate shares the socket's open file
/// description, so it is non-blocking as the socket is (tokio made it so), and what is
/// written through it and through the stream's own write half is one byte stream, ordered
/// by the role the queue gives whichever thread writes.
#[cfg(unix)]
struct DuplicateSocket(std::net::TcpStream);

#[cfg(unix)]
impl crate::writer_queue::InlineWrite for DuplicateSocket {
    fn try_write(&self, buf: &[u8]) -> io::Result<usize> {
        io::Write::write(&mut &self.0, buf)
    }
}

/// The inline write of `stream`, or `None` when its socket cannot be duplicated (the queue
/// then has none, and every message goes through the writer as it always did).
// LINK-SOCKET-SEAM-NOT-APPLICABLE: `stream` is the socket the link was wired with, whose
// options the seam already applied. A duplicate shares the socket, and a socket option
// belongs to the socket, so every option is set on the copy and there is nothing left to
// apply.
#[cfg(unix)]
pub(crate) fn inline_write_of(
    stream: &tokio::net::TcpStream,
) -> Option<Arc<dyn crate::writer_queue::InlineWrite>> {
    use std::os::fd::AsFd;
    let duplicate = stream.as_fd().try_clone_to_owned().ok()?;
    Some(Arc::new(DuplicateSocket(std::net::TcpStream::from(
        duplicate,
    ))))
}

impl StreamWriteDriver {
    /// A write half over `tx`, the sending side of the queue its
    /// [`writer_task`] drains (built by [`stream_outbound_channel`] in every
    /// pipeline). `lowlatency` is the framing flag the lowlatency open helper
    /// flips at Established; `subject` and `endpoints` are what only the
    /// constructing pipeline can resolve.
    pub fn new(
        tx: OutboundTx,
        lowlatency: Arc<AtomicBool>,
        subject: LinkSubject,
        endpoints: Option<KeptLinkEnds>,
    ) -> Self {
        Self {
            #[cfg(feature = "runtime-zero-copy")]
            pooled: tx.is_pooled(),
            tx,
            lowlatency,
            subject,
            endpoints,
            lent: Mutex::new(LentFrames::default()),
            rx_settler: None,
            tcp: None,
        }
    }

    /// This write half over the TCP connection `connection`: the session bounds the batch it
    /// advertises by the MTU its rule gives the connection, so the batch it negotiates, sends
    /// and pools its reads by is no wider, as upstream's link sizes all three by its MTU
    /// (`io/zenoh-transport/src/unicast/link.rs` @
    /// `config.batch.mtu = link.get_mtu().min(config.batch.mtu);`).
    pub(crate) fn over_tcp(
        mut self,
        connection: wz_session_core::session_init_params::TcpConnection,
    ) -> Self {
        self.tcp = Some(connection);
        self
    }

    /// This write half with the settler of its link's read half
    /// ([`StreamReadDriver::rx_settler`]): the session hands the write half the link's
    /// negotiated batch at Established, and the read half's pool is built from it then, as
    /// upstream builds a link's read pool when the link joins its transport.
    pub(crate) fn settling_rx(mut self, settler: LinkArenaSettler) -> Self {
        self.rx_settler = Some(settler);
        self
    }

    /// Put a lent buffer in the table under a free number.
    fn hold_lent(&self, buf: Lent) -> TxSlot {
        let mut lent = self.lent.lock().expect("lent frames poisoned");
        let number = match lent.free.pop() {
            Some(number) => number,
            None => {
                lent.slots.push(None);
                (lent.slots.len() - 1) as u32
            }
        };
        lent.slots[number as usize] = Some(buf);
        TxSlot(number)
    }

    /// The prefix in front of a frame of `len` bytes, by the framing flag as it
    /// stands: the 4-byte LE u32 of lowlatency or the 2-byte LE u16 of the batch
    /// envelope, which is the codec's `StreamEnvelope` length field (the tests
    /// pin it to that SSOT).
    #[cfg(feature = "runtime-zero-copy")]
    fn prefix_for(&self, len: usize) -> ([u8; 4], usize) {
        ((len as u32).to_le_bytes(), self.frame_prefix_len())
    }

    /// R3239 — send a frame the session encoded into a part of a pool slot.
    #[cfg(feature = "runtime-zero-copy")]
    fn send_slot_lent(
        &self,
        lend: crate::writer_queue::TxLend,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        if len > u16::MAX as usize {
            log::warn!("wz-runtime-tokio: outbound frame {len} bytes > 65535; dropping");
            self.tx.abort_lend(lend);
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        let (prefix_bytes, prefix_len) = self.prefix_for(len);
        if start != prefix_len {
            // The framing flag flipped between the grant and now (it flips once,
            // from the u16 prefix to the u32 one, at Established), so the room in
            // front is the wrong size. Move the payload to sit behind the prefix
            // in force, in place, when the lend has the room.
            if prefix_len + len <= lend.capacity() {
                // SAFETY: both `[start, start + len)` and `[prefix_len,
                // prefix_len + len)` lie inside the lend (`start + len` was
                // bounded by the lease, the other is checked above), and the lend
                // is this call's alone; `copy` allows the overlap.
                unsafe {
                    std::ptr::copy(lend.base().add(start), lend.base().add(prefix_len), len);
                }
            } else {
                // The one frame the room in front cannot be widened for: it
                // filled its lend to the last two bytes when the flag flipped.
                // Copied out, the lend given back, and sent through the byte
                // door. One allocation, at most once per link, because the flag
                // flips once; documented rather than silent.
                //
                // SAFETY: the session wrote `[start, start + len)` of the lend.
                let payload =
                    unsafe { std::slice::from_raw_parts(lend.base().add(start), len) }.to_vec();
                self.tx.abort_lend(lend);
                return self.send_prioritized(&payload, reliability, priority);
            }
        }
        // SAFETY: the first `prefix_len` bytes of the lend are this call's to
        // write; the frame behind them is the session's, now complete.
        unsafe {
            std::ptr::copy_nonoverlapping(prefix_bytes.as_ptr(), lend.base(), prefix_len);
        }
        match self.tx.commit(lend, prefix_len + len) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(e) => {
                log::warn!("wz-runtime-tokio: outbound queue refused a lent frame ({e})");
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            }
        }
    }

    /// The length of the prefix this link puts in front of a frame RIGHT NOW: the
    /// 4-byte LE u32 of zenoh's lowlatency streaming, or the 2-byte LE u16 of the
    /// batch envelope. Read from the same flag, for the same reason, as
    /// [`Self::send_prioritized`] reads it.
    fn frame_prefix_len(&self) -> usize {
        if self.lowlatency.load(Ordering::Acquire) {
            4
        } else {
            wz_session_core::link::STREAM_BATCH_LENGTH_BYTES
        }
    }

    /// `bytes` as the stream carries it, in a buffer of its own: behind the length prefix of the
    /// framing this link negotiated. `bytes.len() <= u16::MAX` is the caller's to guarantee.
    fn heap_wire(&self, bytes: &[u8]) -> Vec<u8> {
        if self.lowlatency.load(Ordering::Acquire) {
            // transport-lowlatency — 4-byte LE u32 length prefix + payload (zenoh's
            // lowlatency streamed framing), NOT the u16 batch prefix.
            let mut wire = Vec::with_capacity(4 + bytes.len());
            wire.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            wire.extend_from_slice(bytes);
            wire
        } else {
            // Codec-routed wire shape (single source of truth for the streamed-link
            // envelope); `bytes.len() <= u16::MAX` is the caller's to guarantee.
            StreamEnvelope {
                payload_len: bytes.len() as u16,
                payload: wz_codecs::Bytes::try_from(bytes)
                    .expect("the caller holds a payload within the u16 prefix"),
            }
            .encode_to_vec()
        }
    }

    /// Take a lent buffer back out of the table, freeing its number.
    fn take_lent(&self, slot: TxSlot) -> Lent {
        let mut lent = self.lent.lock().expect("lent frames poisoned");
        let buf = lent.slots[slot.0 as usize]
            .take()
            .expect("a slot the session names is a slot this link lent");
        lent.free.push(slot.0);
        buf
    }
}

impl BoxedLinkDriver for StreamWriteDriver {
    // R311y453 — the §5.16 subject the constructing pipeline resolved, since this
    // driver is shared across six of them. A field read, never a syscall.
    fn link_subject(&self) -> Option<&LinkSubject> {
        Some(&self.subject)
    }

    // R311y473 — the adminspace `{src,dst}` pair the constructing pipeline
    // resolved, for the same six-pipelines reason as the subject above.
    fn link_ends(&self) -> Option<wz_session_core::link::LinkEnds<'_>> {
        self.endpoints
            .as_ref()
            .map(wz_session_core::link::KeptLinkEnds::ends)
    }

    // The session bounds its batch by the connection under its own rule
    // ([`StreamWriteDriver::over_tcp`]).
    fn tcp_connection(&self) -> Option<wz_session_core::session_init_params::TcpConnection> {
        self.tcp
    }

    // Every batch this link writes goes behind the `StreamEnvelope` length, and the
    // session counts it inside the negotiated batch, as zenoh and zenoh-pico do.
    fn batch_length_prefixed(&self) -> bool {
        true
    }

    // The writer queue sits between a frame's hand-over and its write, and stamps the end of
    // every write: the keepalive emitter measures the line from that, not from the hand-over.
    fn reports_wire_writes(&self) -> bool {
        true
    }

    fn ms_since_wire_write(&self) -> Option<u64> {
        self.tx.ms_since_wire_write()
    }

    // A keepalive does not wait in a lane: it is the one frame whose lateness costs the peer its
    // lease, and a lane (or a writer short of CPU) would hold it as long as the data.
    fn send_urgent(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        if bytes.len() > u16::MAX as usize {
            log::warn!(
                "wz-runtime-tokio: urgent frame {} bytes > 65535; dropping",
                bytes.len()
            );
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        match self.tx.send_urgent(self.heap_wire(bytes)) {
            Ok(()) => LinkSendOutcome::Sent,
            Err(e) => {
                log::warn!(
                    "wz-runtime-tokio: outbound channel closed; dropping urgent frame ({e})"
                );
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            }
        }
    }

    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.send_prioritized(bytes, reliability, Priority::DEFAULT)
    }

    fn wait_for_room(
        &self,
        priority: Priority,
        wait: wz_session_core::link::RoomWait,
    ) -> wz_session_core::link::RoomAnswer {
        self.tx.link_room(priority, wait)
    }

    fn try_reserve_room(&self, priority: Priority) -> Option<wz_session_core::link::RoomPermit> {
        self.tx.try_reserve_room(priority)
    }

    fn shape_tx_queue(&self, shape: wz_session_core::link::TxQueueShape) {
        // The shape carries the link's negotiated batch, which is what upstream's read task
        // builds its pool from when the link joins the transport.
        if let Some(settler) = &self.rx_settler {
            settler.settle(shape.batch_bytes);
        }
        self.tx.reshape(shape)
    }

    fn watch_room(&self, waker: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
        self.tx.watch_room(waker)
    }

    // The writer task is the consumer of this queue, and it is the one that runs the
    // hook: when it has nothing to write it flushes what the session staged, which is
    // the pull zenoh's transmission pipeline has (R3367).
    fn set_idle_flush(
        &self,
        hook: Arc<dyn Fn() -> wz_session_core::link::IdleFlush + Send + Sync>,
    ) -> bool {
        self.tx.set_idle_hook(hook);
        true
    }

    fn tx_staged(&self) {
        self.tx.wake_for_flush()
    }

    fn tx_writer_only(&self) {
        self.tx.set_writer_only()
    }

    fn tx_fence(&self) {
        self.tx.fence()
    }

    // R2952 — the block-first slot lives on this link's outbound queue.
    fn block_first_acquire(&self, priority: Priority, wait_us: u64) -> bool {
        self.tx.block_first_acquire(priority, wait_us)
    }

    fn block_first_release(&self, priority: Priority) {
        self.tx.block_first_release(priority)
    }

    fn send_prioritized(
        &self,
        bytes: &[u8],
        _reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        if bytes.len() > u16::MAX as usize {
            // Oversize: drop with a warn rather than overflow the length prefix.
            // zenoh-pico's Z_BATCH_UNICAST_SIZE ceiling is 65535 and the
            // negotiated lowlatency max (49152) is under it, so a larger frame is
            // a wz-side encoder bug — loud, in either framing mode.
            log::warn!(
                "wz-runtime-tokio: outbound frame {} bytes > 65535; dropping",
                bytes.len()
            );
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        // R3239 — a pooled queue takes the frame by COPYING it into a slot of the
        // link's transmit pool, behind the frames already in its lane's newest
        // slot when they leave room: one copy, which a byte door cannot avoid,
        // and no allocation.
        #[cfg(feature = "runtime-zero-copy")]
        if self.pooled {
            let (prefix_bytes, prefix_len) = self.prefix_for(bytes.len());
            return match self
                .tx
                .send_framed(priority, &prefix_bytes[..prefix_len], bytes)
            {
                Ok(()) => LinkSendOutcome::Sent,
                Err(crate::writer_queue::PooledSendError::TooLarge) => {
                    LinkSendOutcome::Dropped(LinkDropCause::Oversize)
                }
                Err(e) => {
                    log::warn!("wz-runtime-tokio: outbound channel closed; dropping frame ({e})");
                    LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
                }
            };
        }
        let wire = self.heap_wire(bytes);
        if let Err(e) = self.tx.send(priority, wire) {
            log::warn!("wz-runtime-tokio: outbound channel closed; dropping frame ({e})");
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        LinkSendOutcome::Sent
    }

    // ARCHITECTURE section 9.1 — lend the session a buffer to encode a frame into,
    // with room in front of it for THIS link's framing, and take it back by
    // OWNERSHIP once the frame is in it.
    //
    // The byte door above is handed a slice, so it has to build a second `Vec`
    // (the prefix and a copy of the bytes) before it can enqueue. A frame encoded
    // behind its own prefix IS the wire, so the buffer goes to the writer as it
    // is: one allocation and no copy where there were two and one. And the writer
    // gives the buffer back once it has written it, so the next frame is built in
    // the same memory and a link in steady state allocates none.
    //
    // R3239 — under `runtime-zero-copy` the buffer is a part of a slot of the
    // link's transmit pool instead, and the frame never leaves the slot: the
    // writer writes it from there and the slot goes home through the pool's
    // completion edge. See `crate::link_tx_pool`.
    fn tx_slot_acquire(&self, want: usize, priority: Priority) -> Option<TxSlotGrant> {
        let headroom = self.frame_prefix_len();
        // `want` is a hint, the codec's worst case. A frame past the u16 length
        // field is dropped by the byte door whatever its size, so nothing is
        // lent past it.
        let need = headroom + want.min(u16::MAX as usize);
        #[cfg(feature = "runtime-zero-copy")]
        if self.pooled {
            let lend = self.tx.lend(priority, need)?;
            return Some(TxSlotGrant {
                slot: self.hold_lent(Lent::Slot(lend)),
                headroom,
            });
        }
        let buf = self.tx.take_buffer(priority, need);
        Some(TxSlotGrant {
            slot: self.hold_lent(Lent::Heap(buf, priority)),
            headroom,
        })
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        let mut lent = self.lent.lock().expect("lent frames poisoned");
        match lent.slots[slot.0 as usize]
            .as_mut()
            .expect("a slot the session names is a slot this link lent")
        {
            // The buffer's heap block does not move while the session writes into
            // it: nothing here touches the `Vec` between the grant and the send.
            Lent::Heap(buf, _) => (buf.as_mut_ptr(), buf.capacity()),
            // The pool is boxed inside the queue the driver holds, so the slot
            // does not move either, and the lend is the session's alone.
            #[cfg(feature = "runtime-zero-copy")]
            Lent::Slot(lend) => (lend.base(), lend.capacity()),
        }
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        // Infallible only in a build without the pool, where `Lent` has one arm.
        #[cfg_attr(
            not(feature = "runtime-zero-copy"),
            allow(clippy::infallible_destructuring_match)
        )]
        // A buffer not sent goes back to the lane it was lent for.
        let (mut wire, lent_for) = match self.take_lent(slot) {
            Lent::Heap(wire, lent_for) => (wire, lent_for),
            #[cfg(feature = "runtime-zero-copy")]
            Lent::Slot(lend) => {
                return self.send_slot_lent(lend, start, len, reliability, priority)
            }
        };
        // Same guard as the byte door. `tx_slot_acquire` asks the allocator for no
        // more than `headroom + u16::MAX`, but a `Vec` may hand back more than it
        // was asked for and the lease bounds the session by what the buffer
        // REPORTS, so the length field's range is checked here and not assumed.
        if len > u16::MAX as usize {
            log::warn!("wz-runtime-tokio: outbound frame {len} bytes > 65535; dropping");
            self.tx.return_buffer(lent_for, wire);
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        let prefix_len = self.frame_prefix_len();
        if start != prefix_len {
            // The framing flag flipped between the grant and now, so the room in
            // front is the wrong size for the framing in force. Send the payload
            // through the byte door, which frames by the flag as it stands.
            //
            // SAFETY: the session wrote `[start, start + len)` of this buffer and
            // says so (`TxLease::send`); the range lies inside its capacity.
            let payload = unsafe { std::slice::from_raw_parts(wire.as_ptr().add(start), len) };
            let outcome = self.send_prioritized(payload, reliability, priority);
            // The byte door copied the payload into a frame of its own.
            self.tx.return_buffer(lent_for, wire);
            return outcome;
        }
        let prefix_bytes = (len as u32).to_le_bytes();
        let prefix = if prefix_len == 4 {
            &prefix_bytes[..]
        } else {
            &prefix_bytes[..2]
        };
        debug_assert!(start + len <= wire.capacity());
        // SAFETY: bytes `[0, start)` are written here and `[start, start + len)` by
        // the session, so all `start + len` are initialised; and `start + len` is
        // within the capacity the lease was bounded by (`tx_slot_storage`).
        unsafe {
            std::ptr::copy_nonoverlapping(prefix.as_ptr(), wire.as_mut_ptr(), prefix_len);
            wire.set_len(start + len);
        }
        if let Err(e) = self.tx.send(priority, wire) {
            log::warn!("wz-runtime-tokio: outbound channel closed; dropping frame ({e})");
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        LinkSendOutcome::Sent
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        match self.take_lent(slot) {
            // Never sent, so nothing else holds it: it is lent again, not freed.
            Lent::Heap(buf, priority) => self.tx.return_buffer(priority, buf),
            // The bytes are not a frame; a slot holding no frame goes home.
            #[cfg(feature = "runtime-zero-copy")]
            Lent::Slot(lend) => self.tx.abort_lend(lend),
        }
    }

    fn open_blocking(&self) {
        // The stream is already connected; open is a no-op on this shape.
    }

    fn close(&self, _: wz_session_core::link::CloseWait) {
        // The writer task exits when every sender clone drops (after the
        // owning scope releases the Arc). Explicit per-frame shutdown from the
        // FSM's release_link would race in-flight enqueues; letting the
        // receiver-drop signal terminate the task is the textbook channel idiom.
    }
}

/// Async writer task. Owns a stream write half `W` (any `AsyncWrite` — TCP's
/// `OwnedWriteHalf` or a rustls `WriteHalf<TlsStream<TcpStream>>`) and drains the
/// outbound queue one PRE-FRAMED wire at a time, writing + flushing each. The
/// length-prefix framing is applied by [`StreamWriteDriver::send_blocking`] at
/// enqueue time (synchronous with the FSM's emit), so a handshake frame enqueued
/// before a lowlatency flag flip stays u16-framed regardless of when it drains —
/// the writer never re-decides framing. Generic over the write half so it is the
/// single home for every byte-stream link.
///
/// R311y519 — exits on ANY of three signals, and the middle one is the new
/// teardown contract: the queue was SEALED and its remaining frames have been
/// handed over ([`OutboundQueue::next`]); every write-driver clone has dropped;
/// or a write failed / stalled past [`WRITER_STALL_MS`](crate::writer_queue::WRITER_STALL_MS)
/// on a sealed queue (logged + bail). The first two shut the write half so the
/// peer observes EOF rather than RST; a bail does not, because a peer that is
/// not reading will not read a shutdown either.
pub async fn writer_task<W>(mut writer: W, mut queue: OutboundQueue)
where
    W: AsyncWrite + Unpin,
{
    // R3366 — `next_wire_packed`, not `next_wire`: this writes a BYTE STREAM, where
    // the frames queued behind the one taken are the next bytes of the same stream,
    // so they leave in the same write. One write per frame was a system call and
    // a lock round per message, and a small-message stream ran fifty times slower
    // than the reference library's for it.
    while let Some(wire) = queue.next_wire_packed().await {
        if !write_wire(&mut writer, &mut queue, wire).await {
            return;
        }
    }
    // Queue finished -> shut the write half cleanly (peer sees EOF, not RST).
    let _ = writer.shutdown().await;
}

/// Write one take of the queue on `writer` and flush it, under the queue's
/// teardown bound ([`OutboundQueue::guarded`]): whether the writer goes on. A
/// failed or stalled write ends it (logged), as a write half that has lost its
/// peer cannot be written again. The body of [`writer_task`], and of any writer
/// that chooses among several write halves per take.
pub(crate) async fn write_wire<W>(
    writer: &mut W,
    queue: &mut OutboundQueue,
    mut wire: crate::writer_queue::WireFrame,
) -> bool
where
    W: AsyncWrite + Unpin,
{
    // R3239 — on a pooled queue the frame is a slot of the link's transmit
    // pool, armed when it was taken off its lane: the write that begins here
    // is the bus master this row has, so the slot is started now and goes
    // home through the completion edge when the write has ended, by
    // `recycle_wire` below or by `wire`'s drop on every other way out.
    wire.begin_write();
    let write = async {
        writer.write_all(&wire).await?;
        writer.flush().await
    };
    match queue.guarded(write).await {
        Some(Ok(())) => {
            // Written and flushed, so the buffer is free: the next frame a
            // link lends can be built in it.
            queue.recycle_wire(wire);
            true
        }
        Some(Err(e)) => {
            log::warn!("wz-runtime-tokio: writer_task write failed: {e}; closing");
            false
        }
        None => {
            log::warn!(
                "wz-runtime-tokio: writer_task stalled past {} ms draining a sealed \
                 queue; the peer has stopped reading. Closing with frames undelivered",
                crate::writer_queue::WRITER_STALL_MS
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R2698 — a DER certificate whose subject carries `common_name`, built with
    /// the same `rcgen` dev-dependency the TLS e2e uses for its own chain.
    ///
    /// A GENERATED certificate rather than a checked-in blob: a fixture that
    /// cannot be read back to its inputs proves only that the parser agrees with
    /// whoever made the file, and a certificate expires, which turns a pinned
    /// blob into a test that fails on a date nobody chose.
    #[cfg(feature = "transport-link-tls")]
    fn der_with_common_name(
        common_name: &str,
    ) -> tokio_rustls::rustls::pki_types::CertificateDer<'static> {
        let mut params = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("valid subject alt name");
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, common_name);
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = params.self_signed(&key).expect("self-signed");
        tokio_rustls::rustls::pki_types::CertificateDer::from(cert.der().to_vec())
    }

    /// R2698 — the ACL's cert-common-name axis reads the LEAF's first common
    /// name. The chain holds TWO certificates with different names so the
    /// assertion separates "read the leaf" from "read any of them", which is the
    /// one behaviour that distinguishes this from its `peer_chain_deadline`
    /// sibling (that one folds the whole chain with `min`).
    #[cfg(feature = "transport-link-tls")]
    #[test]
    fn peer_chain_common_name_reads_the_leaf_not_the_chain() {
        let chain = [
            der_with_common_name("leaf.example"),
            der_with_common_name("issuer.example"),
        ];
        assert_eq!(
            peer_chain_common_name(Some(&chain))
                .ok()
                .flatten()
                .as_deref(),
            Some("leaf.example"),
        );
    }

    /// A leaf whose common name is longer than a link keeps is refused, so the
    /// link it would name is refused (`DialedLink::holding_its_peer_name`); one
    /// of that length is held whole (CONTROL). Turned red by a reading that
    /// drops or cuts the long name rather than refusing it, or a bound read one
    /// byte off.
    #[cfg(feature = "transport-link-tls")]
    #[test]
    fn peer_chain_common_name_refuses_a_name_past_the_bound() {
        use wz_session_core::credential_identity::CommonNameRefused;
        let bound = wz_session_core::caps::LINK_COMMON_NAME_BYTES;
        let at_bound = "n".repeat(bound);
        assert_eq!(
            peer_chain_common_name(Some(&[der_with_common_name(&at_bound)]))
                .ok()
                .flatten()
                .as_deref(),
            Some(at_bound.as_str()),
        );
        assert_eq!(
            peer_chain_common_name(Some(&[der_with_common_name(&"n".repeat(bound + 1))])),
            Err(CommonNameRefused::TooLong { len: bound + 1 }),
        );
    }

    /// R2698 — absent is absent, upstream's single answer for every way a name
    /// can fail to arrive. An empty chain is the `first()?` arm and no chain at
    /// all is the `chain?` arm; both are reachable and both answer `None`.
    #[cfg(feature = "transport-link-tls")]
    #[test]
    fn peer_chain_common_name_answers_none_without_a_certificate() {
        assert_eq!(peer_chain_common_name(None), Ok(None), "no chain");
        assert_eq!(
            peer_chain_common_name(Some(&[])),
            Ok(None),
            "an empty chain"
        );
    }

    /// A self-signed certificate and its key's `SubjectPublicKeyInfo` as
    /// `rcgen` serialises it, which is the oracle: that encoding is built by
    /// `rcgen`'s own writer, not read back through the parser under test.
    #[cfg(feature = "transport-link-tls")]
    fn der_and_spki() -> (
        tokio_rustls::rustls::pki_types::CertificateDer<'static>,
        Vec<u8>,
    ) {
        let params = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .expect("valid subject alt name");
        let key = rcgen::KeyPair::generate().expect("key");
        let cert = params.self_signed(&key).expect("self-signed");
        (
            tokio_rustls::rustls::pki_types::CertificateDer::from(cert.der().to_vec()),
            key.public_key_der(),
        )
    }

    /// D1 — the certificate's credential zid is the LEAF key's, over the SPKI
    /// the key's own writer produces. Two certificates with two keys, so
    /// "read the leaf" is separated from "read any of them".
    #[cfg(feature = "transport-link-tls")]
    #[test]
    fn peer_chain_credential_zid_names_the_leaf_key() {
        use wz_session_core::credential_identity::zid_from_spki_der;
        let (leaf, leaf_spki) = der_and_spki();
        let (issuer, issuer_spki) = der_and_spki();
        assert_ne!(
            zid_from_spki_der(&leaf_spki),
            zid_from_spki_der(&issuer_spki)
        );
        assert_eq!(
            peer_chain_credential_zid(Some(&[leaf, issuer])),
            Some(zid_from_spki_der(&leaf_spki)),
        );
        assert_eq!(peer_chain_credential_zid(None), None, "no chain");
        assert_eq!(peer_chain_credential_zid(Some(&[])), None, "an empty chain");
    }

    /// Oversize frames are dropped by `send_blocking` rather than overflowing
    /// the u16 prefix — the channel stays usable afterwards. (Transport-neutral
    /// guard; exercised here once for both the TCP and TLS write paths.)
    #[tokio::test]
    async fn write_driver_drops_oversize_frame() {
        let (tx, mut rx) = crate::writer_queue::outbound_channel();
        let driver = StreamWriteDriver::new(
            tx,
            Arc::new(AtomicBool::new(false)),
            LinkSubject::UNKNOWN,
            None,
        );
        // R2371 — the drop is now stated DIRECTLY by the return value, where it
        // used to be inferred from what did NOT arrive on the channel. Both
        // assertions are kept: the outcome is the driver's own claim, the
        // channel read is the independent evidence for it.
        assert_eq!(
            driver.send_blocking(&vec![0u8; 65_536], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        assert_eq!(
            driver.send_blocking(b"ok", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        // Only the in-range frame reached the channel, u16-framed at enqueue
        // (2-byte LE len=2 + "ok"); the oversize frame was dropped.
        assert_eq!(
            rx.recv().await.as_deref(),
            Some([0x02, 0x00, b'o', b'k'].as_slice())
        );
    }

    /// A driver over a fresh queue, framing u16 (`lowlatency = false`) or with the
    /// 4-byte lowlatency prefix, and the receiving half to read what it enqueued.
    fn write_driver(
        lowlatency: bool,
    ) -> (
        StreamWriteDriver,
        crate::writer_queue::OutboundRx,
        Arc<AtomicBool>,
    ) {
        let (tx, rx) = crate::writer_queue::outbound_channel();
        let flag = Arc::new(AtomicBool::new(lowlatency));
        let driver = StreamWriteDriver::new(tx, flag.clone(), LinkSubject::UNKNOWN, None);
        (driver, rx, flag)
    }

    /// The driver's reservation is its own queue's: a lane of one batch gives one permit that
    /// holds room until it drops, refuses the next, and a closed queue gives none. A driver that
    /// took the trait's default would promise room for a full lane.
    #[test]
    fn the_write_driver_reserves_room_on_its_own_queue() {
        let (tx, mut rx) =
            crate::writer_queue::outbound_channel_with_capacity([1; Priority::NUM], 4);
        let driver = StreamWriteDriver::new(
            tx,
            Arc::new(AtomicBool::new(false)),
            LinkSubject::UNKNOWN,
            None,
        );
        let permit = driver
            .try_reserve_room(Priority::DEFAULT)
            .expect("the lane has room");
        assert!(permit.is_held());
        assert!(
            driver.try_reserve_room(Priority::DEFAULT).is_none(),
            "the one batch is promised"
        );
        drop(permit);
        assert!(driver.try_reserve_room(Priority::DEFAULT).is_some());
        rx.close();
        assert!(driver.try_reserve_room(Priority::DEFAULT).is_none());
    }

    /// Encode `payload` into a slot the driver lends, the way the session does,
    /// and send it. `None` when the driver lent nothing.
    fn send_lent(driver: &StreamWriteDriver, payload: &[u8]) -> Option<LinkSendOutcome> {
        use wz_session_core::tx_lease::TxLease;
        let mut lease = TxLease::acquire(driver, payload.len(), Priority::DEFAULT)?;
        lease
            .frame_mut()
            .append(payload)
            .expect("the lent buffer holds the frame");
        Some(lease.send(Reliability::Reliable, Priority::DEFAULT))
    }

    /// ARCHITECTURE section 9.1 — a frame encoded into the buffer this link lent is
    /// the wire the byte door would have built from the same bytes: the same
    /// prefix, in both framings, and the codec's own envelope for the u16 one.
    #[tokio::test]
    async fn a_lent_frame_is_the_wire_the_byte_door_builds() {
        for lowlatency in [false, true] {
            for payload in [&b"x"[..], &b"ok"[..], &[0xA5u8; 300][..]] {
                let (driver, mut rx, _flag) = write_driver(lowlatency);
                assert_eq!(
                    driver.send_blocking(payload, Reliability::Reliable),
                    LinkSendOutcome::Sent
                );
                let by_bytes = rx.recv().await.expect("the byte door enqueued a frame");
                assert_eq!(send_lent(&driver, payload), Some(LinkSendOutcome::Sent));
                let by_lend = rx.recv().await.expect("the lend enqueued a frame");
                assert_eq!(
                    by_lend,
                    by_bytes,
                    "lowlatency {lowlatency}, {} bytes",
                    payload.len()
                );
                if !lowlatency {
                    // The u16 framing is the codec's envelope, not a constant of
                    // this file's: the lend writes the prefix by hand, so pin it
                    // to the SSOT the byte door goes through.
                    let envelope = StreamEnvelope {
                        payload_len: payload.len() as u16,
                        payload: wz_codecs::Bytes::try_from(payload)
                            .expect("a test payload fits the u16 stream envelope"),
                    }
                    .encode_to_vec();
                    assert_eq!(by_lend, envelope);
                }
            }
        }
    }

    /// The point of the lend: the buffer the session encoded into IS the buffer
    /// the writer receives. Same heap block, so no second `Vec` and no copy, which
    /// is what the byte door cannot avoid.
    #[tokio::test]
    async fn a_lent_frame_reaches_the_writer_in_the_buffer_it_was_encoded_into() {
        use wz_session_core::tx_lease::TxLease;
        let (driver, mut rx, _flag) = write_driver(false);
        let mut lease = TxLease::acquire(&driver, 64, Priority::DEFAULT).expect("a lent buffer");
        let encoded_into = driver.tx_slot_storage(TxSlot(0)).0 as usize;
        lease.frame_mut().append(b"hello").expect("fits");
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        let wire = rx.recv().await.expect("the frame");
        assert_eq!(wire, [0x05, 0x00, b'h', b'e', b'l', b'l', b'o']);
        assert_eq!(
            wire.as_ptr() as usize,
            encoded_into,
            "the writer got the very buffer the codec wrote into"
        );
    }

    /// A lend the session gives back unsent sends nothing and frees its number for
    /// the next one: an abandoned encode leaks neither a frame nor a slot.
    #[tokio::test]
    async fn an_abandoned_lend_sends_nothing_and_frees_its_number() {
        use wz_session_core::tx_lease::TxLease;
        let (driver, mut rx, _flag) = write_driver(false);
        let first = TxLease::acquire(&driver, 64, Priority::DEFAULT).expect("lent");
        drop(first);
        assert!(
            rx.try_recv().is_none(),
            "an abandoned lend enqueues nothing"
        );
        let again = driver
            .tx_slot_acquire(64, Priority::DEFAULT)
            .expect("lent again");
        assert_eq!(again.slot, TxSlot(0), "the freed number is the one reused");
        driver.tx_slot_abort(again.slot);
    }

    /// The framing is decided when the frame is enqueued, not when the buffer was
    /// lent. If the lowlatency flag flips in between, the room reserved in front
    /// is the wrong size, and the frame must still leave framed as the link is
    /// NOW, which is the byte door's answer for the same payload.
    #[tokio::test]
    async fn a_framing_flip_between_grant_and_send_is_framed_by_the_flag_as_it_stands() {
        use wz_session_core::tx_lease::TxLease;
        let (driver, mut rx, flag) = write_driver(false);
        let mut lease = TxLease::acquire(&driver, 64, Priority::DEFAULT).expect("lent");
        lease.frame_mut().append(b"flip").expect("fits");
        flag.store(true, Ordering::Release);
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        let lent = rx.recv().await.expect("lent frame");
        assert_eq!(
            driver.send_blocking(b"flip", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(lent, rx.recv().await.expect("byte frame"));
        assert_eq!(
            lent[..4],
            [4, 0, 0, 0],
            "lowlatency's u32 prefix, not u16's"
        );
    }

    /// A lend given back unsent is lent again: the next acquire finds the very
    /// buffer, so an abandoned encode costs the link no allocation.
    #[tokio::test]
    async fn an_abandoned_lend_is_lent_again_in_the_same_buffer() {
        let (driver, _rx, _flag) = write_driver(false);
        let first = driver
            .tx_slot_acquire(200, Priority::DEFAULT)
            .expect("lent");
        let at = driver.tx_slot_storage(first.slot).0;
        assert_eq!(
            driver.tx.spare_count(),
            0,
            "CONTROL: nothing kept while lent"
        );
        driver.tx_slot_abort(first.slot);
        // Measured on the pool: an address alone proves nothing, because a freed
        // buffer's address is exactly what the allocator hands the next request.
        assert_eq!(driver.tx.spare_count(), 1, "the abandoned buffer is kept");
        let again = driver
            .tx_slot_acquire(200, Priority::DEFAULT)
            .expect("lent again");
        assert_eq!(driver.tx.spare_count(), 0, "and taken from the pool");
        assert_eq!(driver.tx_slot_storage(again.slot).0, at);
        driver.tx_slot_abort(again.slot);
    }

    /// ARCHITECTURE section 9.1, steady state: once the writer task has written a
    /// lent frame, its buffer is the next one lent. Through the real writer task
    /// over a real byte stream, so the return is the writer's and not a test's.
    #[tokio::test]
    async fn the_writer_task_gives_a_written_buffer_back_to_be_lent_again() {
        use tokio::io::AsyncReadExt;
        use wz_session_core::tx_lease::TxLease;

        let (tx, rx) = crate::writer_queue::outbound_channel();
        let driver = StreamWriteDriver::new(
            tx.clone(),
            Arc::new(AtomicBool::new(false)),
            LinkSubject::UNKNOWN,
            None,
        );
        let (writer_end, mut peer_end) = tokio::io::duplex(4096);
        let _writer =
            crate::writer_queue::WriterHandle::spawn(rx, |queue| writer_task(writer_end, queue));

        let mut seen = std::collections::HashSet::new();
        for round in 0..6u8 {
            let mut lease = TxLease::acquire(&driver, 64, Priority::DEFAULT).expect("lent");
            seen.insert(driver.tx_slot_storage(TxSlot(0)).0 as usize);
            lease.frame_mut().append(&[round; 20]).expect("fits");
            assert_eq!(
                lease.send(Reliability::Reliable, Priority::DEFAULT),
                LinkSendOutcome::Sent
            );
            // The frame as the peer reads it: a u16 length and the bytes.
            let mut got = [0u8; 22];
            peer_end.read_exact(&mut got).await.expect("the frame");
            assert_eq!(&got[2..], &[round; 20]);
            // Written and flushed; wait until the writer has handed the buffer back.
            for _ in 0..200 {
                if tx.spare_count() == 1 {
                    break;
                }
                tokio::task::yield_now().await;
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            assert_eq!(tx.spare_count(), 1, "round {round}: the writer returned it");
        }
        assert_eq!(
            seen.len(),
            1,
            "six frames, one buffer: the steady state allocates none"
        );
    }

    /// The two ends joined: the production session over this driver sends a push
    /// through the lend, and the writer receives the u16 envelope of exactly the
    /// frame a link that lends nothing is handed for the same push.
    ///
    /// Each end is pinned alone above (the session against a fake lender in
    /// `wz-session-core`'s `files::handshake::lent_slot_send`, the driver against
    /// hand-made lent frames), and
    /// a claim true at both ends can still be false in the join: the headroom the
    /// driver grants is the room the session's encode starts after.
    #[cfg(feature = "codec-push")]
    #[tokio::test]
    async fn a_push_over_the_stream_driver_leaves_as_the_u16_envelope_of_the_heap_frame() {
        use crate::runtime_impl::TokioTime;
        use crate::session_glue::new_session_actions;

        struct Collect(Mutex<Vec<Vec<u8>>>);
        impl BoxedLinkDriver for Collect {
            fn send_blocking(&self, bytes: &[u8], _r: Reliability) -> LinkSendOutcome {
                self.0.lock().expect("collect").push(bytes.to_vec());
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
        }

        let params = || {
            let mut p = wz_runtime_tokio_test_support::fixture_session_init_params();
            p.initial_sn = 7;
            p
        };
        // The real driver behind a counter of which door each frame came through:
        // the wire is the same either way, so without it a lend that quietly fell
        // back to the heap would pass this test and prove nothing about the join.
        struct Doors {
            inner: StreamWriteDriver,
            by_slot: std::sync::atomic::AtomicUsize,
            by_bytes: std::sync::atomic::AtomicUsize,
        }
        impl BoxedLinkDriver for Doors {
            fn send_blocking(&self, bytes: &[u8], r: Reliability) -> LinkSendOutcome {
                self.by_bytes.fetch_add(1, Ordering::SeqCst);
                self.inner.send_blocking(bytes, r)
            }
            fn send_prioritized(
                &self,
                bytes: &[u8],
                r: Reliability,
                p: Priority,
            ) -> LinkSendOutcome {
                self.by_bytes.fetch_add(1, Ordering::SeqCst);
                self.inner.send_prioritized(bytes, r, p)
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
            fn tx_slot_acquire(&self, want: usize, p: Priority) -> Option<TxSlotGrant> {
                self.inner.tx_slot_acquire(want, p)
            }
            fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
                self.inner.tx_slot_storage(slot)
            }
            fn tx_slot_send(
                &self,
                slot: TxSlot,
                start: usize,
                len: usize,
                r: Reliability,
                p: Priority,
            ) -> LinkSendOutcome {
                self.by_slot.fetch_add(1, Ordering::SeqCst);
                self.inner.tx_slot_send(slot, start, len, r, p)
            }
            fn tx_slot_abort(&self, slot: TxSlot) {
                self.inner.tx_slot_abort(slot)
            }
        }

        let (inner, mut rx, _flag) = write_driver(false);
        let doors = Arc::new(Doors {
            inner,
            by_slot: Default::default(),
            by_bytes: Default::default(),
        });
        let session = new_session_actions(doors.clone(), params(), TokioTime::new())
            .expect("the heap has room");
        session.enter_established();
        session
            .send_push_literal("home/lent", b"payload", true)
            .expect("push over the stream driver");
        let wire = rx.recv().await.expect("the frame reached the writer");
        assert_eq!(
            (
                doors.by_slot.load(Ordering::SeqCst),
                doors.by_bytes.load(Ordering::SeqCst)
            ),
            (1, 0),
            "the frame went through the lend and not the byte door"
        );

        let control = Arc::new(Collect(Mutex::new(Vec::new())));
        let control_session = new_session_actions(control.clone(), params(), TokioTime::new())
            .expect("the heap has room");
        control_session.enter_established();
        control_session
            .send_push_literal("home/lent", b"payload", true)
            .expect("push over the control");
        let frames = control.0.lock().expect("collect").clone();
        assert_eq!(frames.len(), 1, "one push is one frame");
        let envelope = StreamEnvelope {
            payload_len: frames[0].len() as u16,
            payload: wz_codecs::Bytes::try_from(frames[0].as_slice())
                .expect("a one-push frame fits the u16 stream envelope"),
        }
        .encode_to_vec();
        assert_eq!(wire, envelope);
    }

    /// The batching window over the same driver: the window's frame is opened in
    /// the buffer the driver lends (with its framing room in front), every message
    /// of the window is encoded into it, and the flush enqueues that buffer. One
    /// lend, no byte-door copy, and the writer receives the u16 envelope of the
    /// frame the heap stage builds for the same window.
    #[cfg(all(feature = "codec-push", feature = "transport-batching"))]
    #[tokio::test]
    async fn a_batch_window_over_the_stream_driver_leaves_as_one_lent_buffer() {
        use crate::runtime_impl::TokioTime;
        use crate::session_glue::new_session_actions;

        struct Collect(Mutex<Vec<Vec<u8>>>);
        impl BoxedLinkDriver for Collect {
            fn send_blocking(&self, bytes: &[u8], _r: Reliability) -> LinkSendOutcome {
                self.0.lock().expect("collect").push(bytes.to_vec());
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
        }
        // Which door each frame came through, over the real driver.
        struct Doors {
            inner: StreamWriteDriver,
            lends: std::sync::atomic::AtomicUsize,
            by_slot: std::sync::atomic::AtomicUsize,
            by_bytes: std::sync::atomic::AtomicUsize,
        }
        impl BoxedLinkDriver for Doors {
            fn send_blocking(&self, bytes: &[u8], r: Reliability) -> LinkSendOutcome {
                self.by_bytes.fetch_add(1, Ordering::SeqCst);
                self.inner.send_blocking(bytes, r)
            }
            fn send_prioritized(
                &self,
                bytes: &[u8],
                r: Reliability,
                p: Priority,
            ) -> LinkSendOutcome {
                self.by_bytes.fetch_add(1, Ordering::SeqCst);
                self.inner.send_prioritized(bytes, r, p)
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
            fn tx_slot_acquire(&self, want: usize, p: Priority) -> Option<TxSlotGrant> {
                self.lends.fetch_add(1, Ordering::SeqCst);
                self.inner.tx_slot_acquire(want, p)
            }
            fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
                self.inner.tx_slot_storage(slot)
            }
            fn tx_slot_send(
                &self,
                slot: TxSlot,
                start: usize,
                len: usize,
                r: Reliability,
                p: Priority,
            ) -> LinkSendOutcome {
                self.by_slot.fetch_add(1, Ordering::SeqCst);
                self.inner.tx_slot_send(slot, start, len, r, p)
            }
            fn tx_slot_abort(&self, slot: TxSlot) {
                self.inner.tx_slot_abort(slot)
            }
        }

        let params = || {
            let mut p = wz_runtime_tokio_test_support::fixture_session_init_params();
            p.initial_sn = 7;
            p.batch_size = 200;
            p
        };
        let window = |session: &Arc<crate::session_glue::SessionLinkActions>| {
            session.batch_start().expect("batch_start");
            for payload in [&b"one"[..], b"two", b"three", b"four"] {
                session
                    .send_push_literal("home/batch", payload, true)
                    .expect("push");
            }
            session.batch_stop().expect("batch_stop");
        };

        let (inner, mut rx, _flag) = write_driver(false);
        let doors = Arc::new(Doors {
            inner,
            lends: Default::default(),
            by_slot: Default::default(),
            by_bytes: Default::default(),
        });
        let session = new_session_actions(doors.clone(), params(), TokioTime::new())
            .expect("the heap has room");
        session.enter_established();
        window(&session);
        let wire = rx.recv().await.expect("the batch reached the writer");
        assert_eq!(
            (
                doors.lends.load(Ordering::SeqCst),
                doors.by_slot.load(Ordering::SeqCst),
                doors.by_bytes.load(Ordering::SeqCst)
            ),
            (1, 1, 0),
            "one lend for the window, sent as the slot, nothing through the byte door"
        );
        assert!(rx.try_recv().is_none(), "the whole window is one frame");

        let control = Arc::new(Collect(Mutex::new(Vec::new())));
        let control_session = new_session_actions(control.clone(), params(), TokioTime::new())
            .expect("the heap has room");
        control_session.enter_established();
        window(&control_session);
        let frames = control.0.lock().expect("collect").clone();
        assert_eq!(
            frames.len(),
            1,
            "CONTROL: the heap stage coalesced the window"
        );
        let envelope = StreamEnvelope {
            payload_len: frames[0].len() as u16,
            payload: wz_codecs::Bytes::try_from(frames[0].as_slice())
                .expect("a one-push frame fits the u16 stream envelope"),
        }
        .encode_to_vec();
        assert_eq!(wire, envelope);
    }

    /// A closed channel refuses a lent frame exactly as it refuses a byte one, and
    /// the number it held is free.
    #[tokio::test]
    async fn a_lent_frame_into_a_closed_channel_is_writer_gone_and_frees_its_number() {
        let (driver, rx, _flag) = write_driver(false);
        drop(rx);
        assert_eq!(
            send_lent(&driver, b"late"),
            Some(LinkSendOutcome::Dropped(LinkDropCause::WriterGone))
        );
        let next = driver
            .tx_slot_acquire(8, Priority::DEFAULT)
            .expect("lent again");
        assert_eq!(next.slot, TxSlot(0));
        driver.tx_slot_abort(next.slot);
    }

    /// R3239 — a driver over a POOLED queue (the one `stream_outbound_channel`
    /// builds under `runtime-zero-copy`), and the receiving half.
    #[cfg(feature = "runtime-zero-copy")]
    fn pooled_driver(
        lowlatency: bool,
    ) -> (
        StreamWriteDriver,
        crate::writer_queue::OutboundRx,
        Arc<AtomicBool>,
    ) {
        let (tx, rx) = stream_outbound_channel();
        let flag = Arc::new(AtomicBool::new(lowlatency));
        let driver = StreamWriteDriver::new(tx, flag.clone(), LinkSubject::UNKNOWN, None);
        (driver, rx, flag)
    }

    /// R3239 — on the pooled queue, a frame lent from a pool slot, the same
    /// frame through the byte door, and the heap queue's frame are one wire, in
    /// both framings; and the u16 one is the codec's envelope.
    #[cfg(feature = "runtime-zero-copy")]
    #[tokio::test]
    async fn a_pooled_frame_is_the_wire_the_heap_path_builds() {
        for lowlatency in [false, true] {
            for payload in [&b"x"[..], &[0xA5u8; 300][..], &[0x3Cu8; 20 * 1024][..]] {
                let (heap, mut heap_rx, _f) = write_driver(lowlatency);
                assert_eq!(
                    heap.send_blocking(payload, Reliability::Reliable),
                    LinkSendOutcome::Sent
                );
                let by_heap = heap_rx.recv_wire().await.expect("heap frame");
                assert!(!by_heap.is_pooled());

                let (pooled, mut rx, _flag) = pooled_driver(lowlatency);
                assert!(pooled.tx.is_pooled(), "the stream constructor pools");
                assert_eq!(send_lent(&pooled, payload), Some(LinkSendOutcome::Sent));
                let by_lend = rx.recv_wire().await.expect("lent frame");
                assert!(by_lend.is_pooled(), "the lent frame is a pool slot");
                assert_eq!(
                    pooled.send_blocking(payload, Reliability::Reliable),
                    LinkSendOutcome::Sent
                );
                let by_door = rx.recv_wire().await.expect("byte frame");
                assert!(by_door.is_pooled(), "the byte door copies into a slot");

                assert_eq!(
                    by_lend,
                    by_heap,
                    "lowlatency {lowlatency}, {}",
                    payload.len()
                );
                assert_eq!(
                    by_door,
                    by_heap,
                    "lowlatency {lowlatency}, {}",
                    payload.len()
                );
                if !lowlatency {
                    let envelope = StreamEnvelope {
                        payload_len: payload.len() as u16,
                        payload: wz_codecs::Bytes::try_from(payload)
                            .expect("a test payload fits the u16 stream envelope"),
                    }
                    .encode_to_vec();
                    assert_eq!(by_lend, envelope);
                }
            }
        }
    }

    /// R3239 — the session encodes INTO the pool slot the writer is handed: the
    /// address the lease wrote is the slot the frame leaves from, and the pool
    /// records it armed for the write.
    #[cfg(feature = "runtime-zero-copy")]
    #[tokio::test]
    async fn a_lent_frame_is_written_from_the_slot_it_was_encoded_into() {
        use wz_session_core::tx_lease::TxLease;
        let (driver, mut rx, _flag) = pooled_driver(false);
        let mut lease = TxLease::acquire(&driver, 64, Priority::DEFAULT).expect("lent");
        let encoded_into = driver.tx_slot_storage(TxSlot(0)).0 as usize;
        lease.frame_mut().append(b"hello").expect("fits");
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        let wire = rx.recv_wire().await.expect("the frame");
        assert_eq!(wire, [0x05, 0x00, b'h', b'e', b'l', b'l', b'o']);
        assert_eq!(wire.as_ptr() as usize, encoded_into, "the very slot bytes");
        let idx = wire.slot_index().expect("a slot");
        assert_eq!(
            driver.tx.tx_slot_state(0, idx),
            Some(crate::link_tx_pool::TxSlotState::DmaArmedTx),
            "handed to the writer: armed"
        );
    }

    /// R3239 — the framing flag flipping between the grant and the send is
    /// handled IN the slot (the payload moves behind the wider prefix), and the
    /// frame is the byte door's for the same payload.
    #[cfg(feature = "runtime-zero-copy")]
    #[tokio::test]
    async fn a_pooled_framing_flip_is_framed_in_place_by_the_flag_as_it_stands() {
        use wz_session_core::tx_lease::TxLease;
        let (driver, mut rx, flag) = pooled_driver(false);
        let mut lease = TxLease::acquire(&driver, 64, Priority::DEFAULT).expect("lent");
        lease.frame_mut().append(b"flip").expect("fits");
        flag.store(true, Ordering::Release);
        assert_eq!(
            lease.send(Reliability::Reliable, Priority::DEFAULT),
            LinkSendOutcome::Sent
        );
        let lent = rx.recv_wire().await.expect("lent frame");
        assert!(lent.is_pooled(), "still the slot, not a heap copy");
        assert_eq!(
            driver.send_blocking(b"flip", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(lent, rx.recv_wire().await.expect("byte frame"));
        assert_eq!(lent[..4], [4, 0, 0, 0], "lowlatency's u32 prefix");
    }

    /// R3239 — a pooled queue whose receiver is gone lends nothing and refuses
    /// the byte door as the heap one does, and no slot is left out.
    #[cfg(feature = "runtime-zero-copy")]
    #[tokio::test]
    async fn a_pooled_queue_without_a_writer_is_writer_gone_and_holds_no_slot() {
        let (driver, rx, _flag) = pooled_driver(false);
        drop(rx);
        assert_eq!(send_lent(&driver, b"late"), None);
        assert_eq!(
            driver.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        let (_, free) = driver.tx.tx_pool_stats().expect("pooled");
        assert_eq!(free, crate::session_tx_pool_ap::SLOT_COUNT);
    }

    /// R3239 — the session's push over the POOLED stream driver goes through the
    /// lend, and leaves as the u16 envelope of the frame a link that lends
    /// nothing is handed.
    #[cfg(all(feature = "runtime-zero-copy", feature = "codec-push"))]
    #[tokio::test]
    async fn a_push_over_the_pooled_stream_driver_is_the_envelope_of_the_heap_frame() {
        use crate::runtime_impl::TokioTime;
        use crate::session_glue::new_session_actions;

        struct Collect(Mutex<Vec<Vec<u8>>>);
        impl BoxedLinkDriver for Collect {
            fn send_blocking(&self, bytes: &[u8], _r: Reliability) -> LinkSendOutcome {
                self.0.lock().expect("collect").push(bytes.to_vec());
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
        }
        let params = || {
            let mut p = wz_runtime_tokio_test_support::fixture_session_init_params();
            p.initial_sn = 7;
            p
        };
        let (driver, mut rx, _flag) = pooled_driver(false);
        let driver = Arc::new(driver);
        let session = new_session_actions(driver.clone(), params(), TokioTime::new())
            .expect("the heap has room");
        session.enter_established();
        session
            .send_push_literal("home/lent", b"payload", true)
            .expect("push over the pooled driver");
        let wire = rx.recv_wire().await.expect("the frame");
        assert!(wire.is_pooled());
        let (stats, _) = driver.tx.tx_pool_stats().expect("pooled");
        assert_eq!(
            (stats.lent, stats.copied),
            (1, 0),
            "the frame went through the lend, not the byte door"
        );

        let control = Arc::new(Collect(Mutex::new(Vec::new())));
        let control_session = new_session_actions(control.clone(), params(), TokioTime::new())
            .expect("the heap has room");
        control_session.enter_established();
        control_session
            .send_push_literal("home/lent", b"payload", true)
            .expect("push over the control");
        let frames = control.0.lock().expect("collect").clone();
        assert_eq!(frames.len(), 1, "one push is one frame");
        let envelope = StreamEnvelope {
            payload_len: frames[0].len() as u16,
            payload: wz_codecs::Bytes::try_from(frames[0].as_slice())
                .expect("a one-push frame fits the u16 stream envelope"),
        }
        .encode_to_vec();
        assert_eq!(wire, envelope);
    }

    /// R2608 — an armed read half reports `CertificateExpired` on a signal that
    /// fired BEFORE the poll, without a byte arriving.
    ///
    /// The peer side of the duplex is held open and never written, which is the
    /// state this mechanism exists for: a link whose certificate died while the
    /// peer had nothing to say. `io::empty()` would be the wrong reader -- it
    /// returns EOF at once and the driver would report loss for the ordinary
    /// reason, proving nothing.
    /// Gated with its subject: `set_expiry` exists only where the tls link
    /// does, so a test that calls it must carry the same gate. The three arms
    /// below move together on purpose -- the unarmed control discriminates the
    /// other two, and a control compiled without its subject grades nothing.
    #[cfg(feature = "transport-link-tls")]
    #[tokio::test(start_paused = true)]
    async fn a_fired_signal_loses_the_link_with_no_bytes() {
        let (near, _far) = tokio::io::duplex(64);
        let mut driver = StreamReadDriver::new(
            near,
            Arc::new(AtomicBool::new(false)),
            wz_session_core::session_init_params::RX_BUFFER_SIZE,
        );
        let signal = Arc::new(ExpirySignal::default());
        signal.fire();
        driver.set_expiry(Arc::clone(&signal));
        match driver.poll_event().await {
            LinkEvent::Lost { cause } => assert_eq!(cause, LostCause::CertificateExpired),
            other => panic!("an armed, fired link must be Lost; got {other:?}"),
        }
    }

    /// R2608 — the OTHER half, and the one a pre-check alone would fail: a
    /// signal that fires while the driver is ALREADY PARKED in its read must
    /// still wake it. That is the whole reason this is a `Notify` race and not
    /// a bool, so it gets its own arm rather than riding on the first.
    #[cfg(feature = "transport-link-tls")]
    #[tokio::test(start_paused = true)]
    async fn a_signal_fired_while_parked_still_wakes_the_read() {
        let (near, _far) = tokio::io::duplex(64);
        let mut driver = StreamReadDriver::new(
            near,
            Arc::new(AtomicBool::new(false)),
            wz_session_core::session_init_params::RX_BUFFER_SIZE,
        );
        let signal = Arc::new(ExpirySignal::default());
        driver.set_expiry(Arc::clone(&signal));
        let firing = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            signal.fire();
        });
        match driver.poll_event().await {
            LinkEvent::Lost { cause } => assert_eq!(cause, LostCause::CertificateExpired),
            other => panic!("a parked read must wake on the signal; got {other:?}"),
        }
        firing.await.expect("the firing task completes");
    }

    /// R2608 -- the CONTROL, as a test rather than as an assertion in prose: an
    /// UNARMED driver over the same silent duplex must NOT report loss. Without
    /// this, both arms above would also pass if `poll_event` had been made to
    /// return `Lost` unconditionally.
    #[cfg(feature = "transport-link-tls")]
    #[tokio::test(start_paused = true)]
    async fn an_unarmed_driver_does_not_lose_a_silent_link() {
        let (near, _far) = tokio::io::duplex(64);
        let mut driver = StreamReadDriver::new(
            near,
            Arc::new(AtomicBool::new(false)),
            wz_session_core::session_init_params::RX_BUFFER_SIZE,
        );
        let parked =
            tokio::time::timeout(std::time::Duration::from_secs(3600), driver.poll_event()).await;
        assert!(
            parked.is_err(),
            "an unarmed driver over a silent peer must stay parked, not report loss"
        );
    }

    /// A read half says it is armed once `set_expiry` has armed it, and not
    /// before: the decision a caller reads in place of watching the link.
    #[cfg(feature = "transport-link-tls")]
    #[tokio::test]
    async fn a_read_half_says_whether_its_expiry_was_armed() {
        let (near, _far) = tokio::io::duplex(64);
        let mut driver = StreamReadDriver::new(
            near,
            Arc::new(AtomicBool::new(false)),
            wz_session_core::session_init_params::RX_BUFFER_SIZE,
        );
        assert!(!driver.expiry_armed(), "a new read half has no expiry");
        driver.set_expiry(Arc::new(ExpirySignal::default()));
        assert!(driver.expiry_armed(), "set_expiry arms the read half");
    }
}
