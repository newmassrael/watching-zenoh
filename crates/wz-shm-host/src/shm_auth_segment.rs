// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The POSIX AUTH SEGMENT behind zenoh's SHM establishment challenge-response
//! (`session-extshm`) — the `std` half of the split whose wire format lives in
//! `wz_session_core::extshm`.
//!
//! ## Why a segment and not a token
//!
//! zenoh does not prove shared memory by exchanging a secret. Each peer creates
//! a real POSIX shm object holding a random challenge; answering with that
//! challenge demonstrates the answerer could `mmap` the object, which is the
//! only evidence that the two processes genuinely share memory rather than both
//! merely claiming to. A token exchange would pass between two hosts that share
//! nothing (`io/zenoh-transport/src/unicast/establishment/ext/shm/segment.rs`
//! @ `pub struct TXAuthSegment`; 1.10.0 split the old single
//! `ext/shm.rs` @ REMOVED into
//! `ext/shm/{mod,auth,handoff,segment}.rs` and moved the segment out of
//! `zenoh-shm`'s array type,
//! `commons/zenoh-shm/src/posix_shm/array.rs` @ `pub struct ArrayInSHM<ID, Elem, ElemIndex>`).
//!
//! ## The layout is a wire format
//!
//! A foreign zenohd opens this object and reads it as
//! `StructInSHM<AuthSegmentID, ShmTransportMetadata>` — one `#[repr(C)]` struct
//! at offset 0, with no header of its own:
//!
//! | byte | field | note |
//! |---|---|---|
//! | 0 | `id_count: u64` | count of the protocol ids that follow |
//! | 8 | `challenge: u64` | VERBATIM; see below |
//! | 16 | `version: u64` | `SHM_VERSION` = `2` |
//! | 24 | `protocols: [ProtocolID; 256]` | `u32` each; `POSIX_PROTOCOL_ID = 0` |
//! | 1048 | `shm_counters: [AtomicU32; 762 + 2048]` | the handoff counters |
//!
//! ## What R2240 moved, and why each half had to move
//!
//! Until 1.10.0 this was an `ArrayInSHM` of four `u64`s — `[len, !challenge,
//! version, protocols…]`, 32 bytes — and the challenge was stored BITWISE
//! NEGATED, which upstream's own comment justified as anti-probing between
//! versioned implementations. **1.10.0 stores it verbatim.** The three scalars
//! kept their byte offsets, so the change is invisible to an offset-by-offset
//! reading and shows up only as a peer whose echo never validates: a zenohd
//! reads byte 8, echoes what it finds, and this node compares it against the
//! un-negated value it holds.
//!
//! The version word moved 1 -> 2 in the same release, and upstream does NOT
//! check the peer's copy — `validate()` is only ever called on the LOCAL
//! segment (`establishment/ext/shm/auth.rs`, the two `self.inner.validate(..)`
//! calls). So this node's `version` is written for a wz peer and for a future
//! upstream that does look; what makes THIS node interoperate is that its
//! READER accepts `2`.
//!
//! The protocol list is not decoration. Upstream reads it after establishment
//! — `PartnerShmConfig::supports_protocol` in `common/shm/interop.rs` asks
//! `link_partner_segment.protocols().contains(&protocol)` before sending an SHM
//! buffer — so a segment that establishes with an empty list negotiates and
//! then carries nothing.
//!
//! The object NAME is equally a wire format: zenoh calls
//! `shm_open("{id}.zenoh", ..)` (`shm/unix.rs:256`), where `id` is the `u32`
//! rendered in DECIMAL. On Linux that is the file `/dev/shm/{id}.zenoh`.
//!
//! ## The segment is `zenoh-shm`'s
//!
//! The object is made and opened by `zenoh-shm`'s `StructInSHM`, the type upstream's own
//! transport makes it with, so its name, its mode, the shared advisory lock every holder takes and
//! the unlink by the last of them are upstream's and no copy of them lives in this crate
//! (`docs/shm-transport.md`, section 6).
use std::collections::VecDeque;
use std::io;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Weak};

use wz_host_sync::Mutex;
use wz_session_core::extshm::{
    decode_shm_descriptor, ShmAuthenticator, ShmDescriptor, ShmHandoff, ShmHandoffRefused,
    ShmTxHandoff, ShmTxTransaction, SHM_PRIORITY_BANDS,
};
use zenoh_shm::metadata::descriptor::MetadataDescriptor;
use zenoh_shm::posix_shm::struct_in_shm::StructInSHM;
use zenoh_shm::version::SHM_VERSION;
use zenoh_shm::{ShmBufHardRef, ShmBufInfo};

/// zenoh `POSIX_PROTOCOL_ID` (`api/protocol_implementations/posix/protocol_id.rs`,
/// `pub const POSIX_PROTOCOL_ID: ProtocolID = 0`). `ProtocolID` is a `u32` in
/// 1.10.0, which is why the protocol slots below are four bytes and not eight.
const POSIX_PROTOCOL_ID: u32 = 0;

/// `protocols: [ProtocolID; 256]`.
const PROTOCOL_SLOTS: usize = 256;
/// `shm_counters: [AtomicU32; 762 + 2048]`, restated as upstream spells the sum
/// so a reader can join the two halves to the declaration.
const COUNTER_SLOTS: usize = 762 + 2048;

/// The one protocol the segment of wz's DEFAULT reader advertises (a reader built from a client
/// storage lists that storage's protocols instead, see [`ShmAuthSegment::create_listing`]).
/// Upstream's `PartnerShmConfig::supports_protocol` (`common/shm/interop.rs`,
/// `link_partner_segment.protocols().contains`) reads it when it decides whether wz can be SENT
/// an SHM buffer, so an empty list would establish and then never carry anything.
const WZ_PROTOCOLS: [u32; 1] = [POSIX_PROTOCOL_ID];

/// The segment's layout, field for field upstream's
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/segment.rs` @
/// `struct ShmTransportMetadata {`): a foreign process dereferences the mapping as this type.
#[repr(C)]
struct ShmTransportMetadata {
    id_count: u64,
    challenge: u64,
    version: u64,
    protocols: [u32; PROTOCOL_SLOTS],
    shm_counters: [AtomicU32; COUNTER_SLOTS],
}

/// 3 x u64 + 256 x u32 + 2810 x AtomicU32 = 12288, at an 8-byte alignment the total already
/// satisfies: what a foreign reader maps.
const SEGMENT_BYTES: usize = 12_288;
const _: () = assert!(core::mem::size_of::<ShmTransportMetadata>() == SEGMENT_BYTES);

/// The object, as both its maker and a peer that opens it hold it.
type AuthObject = StructInSHM<u32, ShmTransportMetadata>;

/// This node's own auth segment: created once at bring-up, unlinked by the last holder.
///
/// A peer that opens it after the unlink gets `None`, i.e. "no SHM", which is the correct
/// outcome.
pub struct ShmAuthSegment {
    segment: AuthObject,
    challenge: u64,
    /// The counters of the segment nobody has leased, first in first out, as upstream's
    /// transmit segment keeps them (`io/zenoh-transport/src/unicast/establishment/ext/shm/segment.rs` @
    /// `available_shm_counters: Arc<std::sync::Mutex<VecDeque<ShmCounterID>>>,`).
    free_counters: Mutex<VecDeque<u16>>,
}

impl ShmAuthSegment {
    /// Create this node's segment with `challenge`. `challenge` is the caller's random u64; it
    /// is stored VERBATIM per upstream -- 1.5.0 negated it, 1.10.0 does not, and a peer reading
    /// the negated form echoes a value that can never validate.
    pub fn create(challenge: u64) -> io::Result<Self> {
        Self::create_listing(challenge, &WZ_PROTOCOLS)
    }

    /// [`Self::create`] listing `protocols`, the ones this node's READER can resolve, where
    /// `create` lists the one wz's default reader has (POSIX). The list is what a peer's sender
    /// reads to decide whether this node can be sent a buffer's descriptor, so it must be the
    /// reader's own and never a wider one: a protocol listed here that the reader cannot resolve
    /// is a descriptor dropped on arrival.
    ///
    /// `InvalidInput` when there are more ids than the segment has slots.
    pub fn create_listing(challenge: u64, protocols: &[u32]) -> io::Result<Self> {
        if protocols.len() > PROTOCOL_SLOTS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} protocols do not fit an auth segment of {PROTOCOL_SLOTS} slots",
                    protocols.len()
                ),
            ));
        }
        let mut segment = AuthObject::create().map_err(|e| io::Error::other(e.to_string()))?;
        segment.id_count = protocols.len() as u64;
        segment.challenge = challenge;
        segment.version = SHM_VERSION;
        segment.protocols[..protocols.len()].copy_from_slice(protocols);
        Ok(Self {
            segment,
            challenge,
            free_counters: Mutex::new((0..COUNTER_SLOTS as u16).collect()),
        })
    }

    /// The counter `id` names, as an atomic every process that maps this object shares.
    ///
    /// # Panics
    ///
    /// When `id` is past the array; an id comes only from [`Self::lease_counters`].
    fn counter(&self, id: u16) -> &AtomicU32 {
        &self.segment.shm_counters[usize::from(id)]
    }

    /// Lease one counter per priority band and zero them, as upstream's
    /// `ShmTXCounterLease::new` does (`io/zenoh-transport/src/unicast/establishment/ext/shm/segment.rs`
    /// @ `// Reset counter to 0 when lease is created`). `None` when fewer than a band's worth are
    /// free, which upstream reports as `No available SHM counters` and treats as no handoff.
    fn lease_counters(&self) -> Option<[u16; SHM_PRIORITY_BANDS]> {
        let mut free = self.free_counters.lock();
        if free.len() < SHM_PRIORITY_BANDS {
            return None;
        }
        let mut ids = [0u16; SHM_PRIORITY_BANDS];
        for id in &mut ids {
            *id = free.pop_front()?;
            self.counter(*id).store(0, Ordering::SeqCst);
        }
        Some(ids)
    }

    /// Give leased counters back, to the FRONT of the free list, as upstream's lease does when it
    /// drops (`io/zenoh-transport/src/unicast/establishment/ext/shm/segment.rs` @
    /// `zlock!(self.segment.available_shm_counters).push_front(self.counter_index);`).
    fn return_counters(&self, ids: &[u16; SHM_PRIORITY_BANDS]) {
        let mut free = self.free_counters.lock();
        for &id in ids.iter().rev() {
            free.push_front(id);
        }
    }

    /// This segment's id -- the value that goes on the wire.
    pub fn id(&self) -> u32 {
        self.segment.id()
    }

    /// The challenge a peer must echo back to prove it mapped this segment.
    pub fn challenge(&self) -> u64 {
        self.challenge
    }

    /// How many slices the counter `id` still counts: sent on the band it was leased for and not
    /// yet acknowledged by the peer that maps this segment. A diagnostic, as
    /// [`tx_handoff_holds`] is, read where a sender's handoff is held by a session the reader
    /// cannot reach into.
    ///
    /// # Panics
    ///
    /// When `id` is past the array; an id comes only from a handoff's `counters`.
    pub fn owed(&self, id: u16) -> u32 {
        self.counter(id).load(Ordering::SeqCst)
    }
}

/// A PEER's auth segment, opened as upstream opens it, when it carries the version this node
/// speaks. `None` -- never an error -- when the object does not exist, is too small for the
/// layout, or carries another `SHM_VERSION`.
fn open_peer(segment_id: u32) -> Option<AuthObject> {
    let segment = AuthObject::open(segment_id).ok()?;
    (segment.version == SHM_VERSION).then_some(segment)
}

/// Open a PEER's auth segment by id and read its challenge.
///
/// `None` when the object does not exist, is too small for the layout, or carries another
/// `SHM_VERSION`. zenoh treats every one of those
/// as "this peer does not do SHM with me" and continues the handshake (`recv_init_ack` returns
/// `Ok(None)`), so surfacing them as failures would turn a benign mismatch into a dropped session.
pub fn open_peer_challenge(segment_id: u32) -> Option<u64> {
    // Verbatim, the mirror of `create`.
    open_peer(segment_id).map(|segment| segment.challenge)
}

/// The protocol ids a PEER's auth segment lists: the shared-memory protocols its reader has a
/// client for, which is what decides whether this node may send it a descriptor (upstream's
/// `io/zenoh-transport/src/common/shm/interop.rs` @ `link_partner_segment.protocols().contains`,
/// which `supports_protocol` answers from).
///
/// `None`, like [`open_peer_challenge`], when the segment cannot be opened, and also when the
/// count it names is past the array: a list that cannot be trusted is an UNKNOWN list, which the
/// sender does not act on, and not an empty one, which would withhold every descriptor from a
/// peer that may take them. The establishment never refuses a peer for its list, because upstream
/// does not: the list is consulted at send time.
pub fn open_peer_protocols(segment_id: u32) -> Option<Vec<u32>> {
    let segment = open_peer(segment_id)?;
    let count = usize::try_from(segment.id_count).ok()?;
    (count <= PROTOCOL_SLOTS).then(|| segment.protocols[..count].to_vec())
}

/// A PEER's handoff counters, opened for writing: the means of telling a zenoh sender that a
/// shared-memory slice it sent has arrived.
///
/// The sender keeps a hard reference to every buffer it sends until the receiver lowers one of
/// the counters in the sender's auth segment, one counter per priority, at the ids the sender
/// named in its Open message (`io/zenoh-transport/src/unicast/establishment/ext/shm/segment.rs` @
/// `pub fn counter_decrease(&self) {`). This holds that segment mapped and the eight ids, and
/// `ShmHandoff::on_rx` lowers the one named for a message's priority.
///
/// The decrement SATURATES at zero where upstream's wraps. A counter that was lowered below zero
/// would read as four billion and be larger than the number of buffers the sender holds for ever,
/// which is a sender that never lets go of anything again, so a mismatch between what was sent and
/// what is acknowledged must cost a missed acknowledgement and not the whole channel.
pub struct PeerHandoff {
    segment: AuthObject,
    ids: [u16; SHM_PRIORITY_BANDS],
}

impl PeerHandoff {
    /// Open the peer's auth segment `segment_id` with the counter ids it named for each
    /// priority.
    ///
    /// `None` when the segment cannot be opened or carries another `SHM_VERSION`, or when any id names a
    /// counter past the array: upstream refuses such an id when it builds its channel
    /// (`ShmRXCounterLease::new` @ `Invalid counter index`) and carries on without a handoff,
    /// which is the same outcome here.
    pub fn open(segment_id: u32, ids: &[u16; SHM_PRIORITY_BANDS]) -> Option<Self> {
        let segment = open_peer(segment_id)?;
        if ids.iter().any(|&id| usize::from(id) >= COUNTER_SLOTS) {
            return None;
        }
        Some(Self { segment, ids: *ids })
    }

    /// The counter `id` names. `id` was checked against the array at `open`.
    fn counter(&self, id: u16) -> &AtomicU32 {
        &self.segment.shm_counters[usize::from(id)]
    }
}

impl ShmHandoff for PeerHandoff {
    fn on_rx(&self, band: usize) {
        // A band past the eight priorities holds no counter: nothing to lower.
        let Some(&id) = self.ids.get(band) else {
            return;
        };
        // Release, so the reads this node made of the buffer happen before the
        // sender sees that the buffer was acknowledged.
        let _ = self
            .counter(id)
            .try_update(Ordering::Release, Ordering::Relaxed, |n| n.checked_sub(1));
    }
}

/// The hard reference of the chunk a sent descriptor names: what keeps the chunk confirmed until
/// its receiver acknowledges it, as upstream's handoff keeps the `ShmBufHardRef` of each buffer
/// it sends (`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @
/// `handoffs: lockfree::queue::Queue<Option<ShmBufHardRef>>,`). `None` when the descriptor does
/// not name a chunk this process can link, or one of another generation.
fn hard_ref_of(descriptor: &ShmDescriptor) -> Option<ShmBufHardRef> {
    let info = ShmBufInfo::new(
        NonZeroUsize::new(descriptor.data_len as usize)?,
        MetadataDescriptor {
            id: descriptor.metadata_id,
            index: descriptor.metadata_index,
        },
        descriptor.generation,
    );
    ShmBufHardRef::of_info(&info).ok()
}

/// What a node that SENDS shared memory keeps of one peer's counters, shared between the handoff
/// the session sends through and the poll that lets chunks go.
struct TxInner {
    segment: Arc<ShmAuthSegment>,
    /// The counter this node leased for each priority band, named in its Open messages.
    ids: [u16; SHM_PRIORITY_BANDS],
    /// For each band, the chunks sent and not yet acknowledged.
    queues: [Unacknowledged; SHM_PRIORITY_BANDS],
    /// The reactor that polls this handoff runs while it lives. Last, so that it is let go of
    /// after the chunks the queues kept.
    _reactor: crate::shm_buffer::ReactorHold,
}

/// The chunks of one band sent and not yet acknowledged, oldest first, each kept confirmed by its
/// entry. An entry is `None` for a slice whose chunk this node could not keep confirmed: the slice
/// was counted, because the peer will lower the counter for it.
struct Unacknowledged(Mutex<VecDeque<Option<ShmBufHardRef>>>);

impl Unacknowledged {
    const fn new() -> Self {
        Self(Mutex::new(VecDeque::new()))
    }

    /// Keep the slices of one message, each counted in the band's counter before this. Answers
    /// whether they are the first the band keeps: what no poll is due for yet.
    fn keep(&self, slices: Vec<Option<ShmBufHardRef>>) -> bool {
        let mut queue = self.0.lock();
        let first = queue.is_empty() && !slices.is_empty();
        queue.extend(slices);
        first
    }

    /// Let go of the oldest `len - counter` chunks: the receiver has lowered the counter by one per
    /// slice it mapped, so the chunks beyond what the counter still counts are the acknowledged
    /// ones, as upstream's reactor computes it
    /// (`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @
    /// `let to_pop = self.handoffs_len.load(SeqCst) as isize - self.counter.counter() as isize;`).
    ///
    /// The counter is read with the queue held: every slice in the queue was counted before it was
    /// kept, so what is read there counts each one its receiver has not acknowledged. Read before
    /// the queue is taken, it misses a message sent between the two, whose chunk would go back to
    /// its provider with its receiver still to read it. Answers whether any is left.
    fn let_go(&self, counter: &AtomicU32) -> bool {
        loop {
            let acknowledged = {
                let mut queue = self.0.lock();
                // Acquire, with the receiver's Release: what it read of the chunk it read before
                // the chunk is let go of.
                if queue.len() <= counter.load(Ordering::Acquire) as usize {
                    return !queue.is_empty();
                }
                queue.pop_front()
            };
            // Dropping a hard reference takes the confirmator's lock, so it is dropped with the
            // queue's let go of.
            drop(acknowledged);
        }
    }
}

impl TxInner {
    /// Let go of the chunks each band's receiver has acknowledged. Answers whether any is left.
    fn poll(&self) -> bool {
        let mut left = false;
        for (band, queue) in self.queues.iter().enumerate() {
            left |= queue.let_go(self.segment.counter(self.ids[band]));
        }
        left
    }

    /// How many sent chunks this handoff keeps confirmed.
    fn holds(&self) -> usize {
        self.queues
            .iter()
            .map(|queue| {
                queue
                    .0
                    .lock()
                    .iter()
                    .filter(|entry| entry.is_some())
                    .count()
            })
            .sum()
    }
}

impl Drop for TxInner {
    fn drop(&mut self) {
        self.segment.return_counters(&self.ids);
    }
}

/// The transmit handoffs this process operates, so one thread can poll them all: upstream's
/// `GLOBAL_HANDOFF_REACTOR`. A handoff its session let go of leaves as the next one comes
/// ([`PosixTxHandoff::new`]), so nothing here takes memory after the handoff's open.
fn tx_registry() -> &'static Mutex<Vec<Weak<TxInner>>> {
    static REGISTRY: Mutex<Vec<Weak<TxInner>>> = Mutex::new(Vec::new());
    &REGISTRY
}

/// The transmit handoffs alive now.
fn live_tx_handoffs() -> Vec<Arc<TxInner>> {
    tx_registry()
        .lock()
        .iter()
        .filter_map(Weak::upgrade)
        .collect()
}

/// One poll of every transmit handoff of the process, which answers whether any keeps a chunk
/// still: run by the reactor of `crate::shm_buffer` on the validator's clock, which is the
/// interval upstream's reactor sleeps.
///
/// Each handoff is taken alone, with the registry let go of before its poll: it takes no memory
/// for a list of them, and the last hold of one drops with no lock held. From the last to the
/// first, so one that leaves the registry beside the walk moves none past it unpolled.
pub(crate) fn poll_tx_handoffs() -> bool {
    let mut left = false;
    let mut at = tx_registry().lock().len();
    while at > 0 {
        at -= 1;
        let handoff = tx_registry().lock().get(at).and_then(Weak::upgrade);
        if let Some(handoff) = handoff {
            left |= handoff.poll();
        }
    }
    left
}

/// How many sent chunks the transmit handoffs of the process keep confirmed for receivers that
/// have not yet acknowledged them. A diagnostic: the witness that what a sender kept for a
/// receiver is let go of once the receiver acknowledges is this count returning to where it was.
pub fn tx_handoff_holds() -> usize {
    live_tx_handoffs()
        .iter()
        .map(|handoff| handoff.holds())
        .sum()
}

/// This node's handoff as a SENDER: eight counters leased from its auth segment, one per priority
/// band, and the chunks it keeps confirmed against them.
pub struct PosixTxHandoff {
    inner: Arc<TxInner>,
}

impl PosixTxHandoff {
    /// Lease a band's worth of counters from `segment`. `None` when the segment has none to give.
    fn new(segment: Arc<ShmAuthSegment>) -> Option<Self> {
        let ids = segment.lease_counters()?;
        let inner = Arc::new(TxInner {
            segment,
            ids,
            queues: std::array::from_fn(|_| Unacknowledged::new()),
            _reactor: crate::shm_buffer::hold_reactor(),
        });
        let mut registry = tx_registry().lock();
        registry.retain(|handoff| handoff.strong_count() > 0);
        registry.push(Arc::downgrade(&inner));
        drop(registry);
        Some(Self { inner })
    }
}

impl ShmTxHandoff for PosixTxHandoff {
    fn counters(&self) -> [u16; SHM_PRIORITY_BANDS] {
        self.inner.ids
    }

    fn begin(&self, band: usize) -> Box<dyn ShmTxTransaction> {
        Box::new(PosixTxTransaction {
            inner: Arc::clone(&self.inner),
            band: band.min(SHM_PRIORITY_BANDS - 1),
            held: Vec::new(),
            committed: false,
        })
    }
}

/// One message's slices, declared to the counter of its band and kept confirmed.
struct PosixTxTransaction {
    inner: Arc<TxInner>,
    band: usize,
    held: Vec<Option<ShmBufHardRef>>,
    committed: bool,
}

impl ShmTxTransaction for PosixTxTransaction {
    fn on_tx(&mut self, descriptor: &[u8]) {
        let confirmed = decode_shm_descriptor(descriptor).and_then(|d| hard_ref_of(&d));
        self.inner
            .segment
            .counter(self.inner.ids[self.band])
            .fetch_add(1, Ordering::SeqCst);
        self.held.push(confirmed);
    }

    fn commit(mut self: Box<Self>) {
        self.committed = true;
        let held = std::mem::take(&mut self.held);
        if self.inner.queues[self.band].keep(held) {
            crate::shm_buffer::wake_reactor();
        }
    }
}

impl Drop for PosixTxTransaction {
    fn drop(&mut self) {
        if !self.committed && !self.held.is_empty() {
            // The message did not leave: no peer will lower the counter for these slices.
            self.inner
                .segment
                .counter(self.inner.ids[self.band])
                .fetch_sub(self.held.len() as u32, Ordering::SeqCst);
        }
    }
}

/// The [`ShmAuthenticator`] a session is handed at bring-up: this node's own
/// segment plus the ability to open a peer's. A clone shares the segment, so a session that
/// installs one on each of its links leases every link's handoff counters from the one segment.
#[derive(Clone)]
pub struct PosixShmAuthenticator {
    segment: Arc<ShmAuthSegment>,
}

impl PosixShmAuthenticator {
    /// Create this node's auth segment with a fresh challenge.
    ///
    /// The challenge is drawn from the same `getrandom` source the rest of the
    /// AP uses for handshake nonces, not from a counter: it is the value a peer
    /// must not be able to guess without mapping the segment, so a predictable
    /// one would make the whole exchange decorative.
    pub fn new() -> io::Result<Self> {
        Self::with_protocols(&WZ_PROTOCOLS)
    }

    /// R3065 -- [`Self::new`] for a node whose reader resolves `protocols` and not POSIX alone.
    pub fn with_protocols(protocols: &[u32]) -> io::Result<Self> {
        let mut bytes = [0u8; 8];
        getrandom::getrandom(&mut bytes)
            .map_err(|e| io::Error::other(format!("getrandom: {e}")))?;
        let segment = Arc::new(ShmAuthSegment::create_listing(
            u64::from_ne_bytes(bytes),
            protocols,
        )?);
        Ok(Self { segment })
    }

    /// This node's own segment: the one a peer maps, and the one every handoff the
    /// authenticator leases counts against.
    pub fn segment(&self) -> &Arc<ShmAuthSegment> {
        &self.segment
    }
}

impl ShmAuthenticator for PosixShmAuthenticator {
    fn local_segment_id(&self) -> u32 {
        self.segment.id()
    }

    fn local_challenge(&self) -> u64 {
        self.segment.challenge()
    }

    fn open_peer_challenge(&self, segment_id: u32) -> Option<u64> {
        open_peer_challenge(segment_id)
    }

    fn open_peer_protocols(&self, segment_id: u32) -> Option<Vec<u32>> {
        open_peer_protocols(segment_id)
    }

    fn open_peer_handoff(
        &self,
        peer_segment: u32,
        counters: &[u16; SHM_PRIORITY_BANDS],
    ) -> Result<Option<Box<dyn ShmHandoff>>, ShmHandoffRefused> {
        // A segment that cannot be mapped, or a counter outside its array, is zenoh's `Handoff
        // channel creation error`, which 1.10.2 answers by refusing the link.
        PeerHandoff::open(peer_segment, counters)
            .map(|handoff| Some(Box::new(handoff) as Box<dyn ShmHandoff>))
            .ok_or(ShmHandoffRefused)
    }

    /// R3122 -- a band of counters leased from this node's segment for ONE link, `None` when the
    /// segment has none left to give, which declares the counter block `Disabled`. The segment
    /// is the session's own, so the pool serves every link the session ever opens; the lease goes
    /// back when the link lets go of the handoff.
    fn lease_tx_handoff(&self) -> Option<Arc<dyn ShmTxHandoff>> {
        PosixTxHandoff::new(Arc::clone(&self.segment))
            .map(|tx| Arc::new(tx) as Arc<dyn ShmTxHandoff>)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use zenoh_shm::posix_shm::segment::Segment;

    /// The bytes of auth segment `id` as a foreign reader maps them, before any layout is laid on
    /// them.
    fn raw_bytes(id: u32) -> Vec<u8> {
        let segment = Segment::<u32>::open(id).expect("open the segment");
        // SAFETY: the mapping is `len` bytes long and lives until `segment` drops, after the copy.
        unsafe { std::slice::from_raw_parts(segment.as_ptr(), segment.len().get()) }.to_vec()
    }

    fn u64_at(raw: &[u8], offset: usize) -> u64 {
        u64::from_ne_bytes(raw[offset..offset + 8].try_into().expect("eight bytes"))
    }

    fn u32_at(raw: &[u8], offset: usize) -> u32 {
        u32::from_ne_bytes(raw[offset..offset + 4].try_into().expect("four bytes"))
    }

    /// A second mapping of auth segment `id`, through which a test writes what a peer's own process
    /// would.
    fn peer_mapping(id: u32) -> AuthObject {
        AuthObject::open(id).expect("open the segment")
    }

    /// The round trip through a REAL shared-memory object: create, then re-open by id through the
    /// path a foreign peer would use and recover the challenge.
    #[test]
    fn a_created_segment_is_reopenable_by_id_and_yields_its_challenge() {
        let seg = ShmAuthSegment::create(0xDEAD_BEEF_CAFE_F00D).expect("create");
        assert_eq!(open_peer_challenge(seg.id()), Some(0xDEAD_BEEF_CAFE_F00D));

        let id = seg.id();
        drop(seg);
        assert_eq!(
            open_peer_challenge(id),
            None,
            "the last holder unlinks the segment, so a later open reads as no-SHM"
        );
    }

    /// The challenge is stored VERBATIM, as 1.10.0 stores it. Asserted on the RAW BYTES rather
    /// than through the accessor, because the accessor would pass either way if writer and reader
    /// agreed on a negation, and it is the raw bytes a zenohd reads.
    #[test]
    fn the_challenge_is_stored_verbatim_on_the_page() {
        let challenge = 0x0123_4567_89AB_CDEFu64;
        let seg = ShmAuthSegment::create(challenge).expect("create");
        let raw = raw_bytes(seg.id());
        assert_eq!(u64_at(&raw, 8), challenge);
        assert_ne!(
            u64_at(&raw, 8),
            !challenge,
            "storing it inverted is the 1.5.0 shape, and the bug this pins"
        );
    }

    /// The rest of the layout is what a foreign reader indexes into: the protocol COUNT at byte 0,
    /// the VERSION at byte 16, `POSIX_PROTOCOL_ID` as a `u32` at byte 24, and the whole object
    /// exactly the size of upstream's struct.
    #[test]
    fn the_struct_layout_matches_what_a_foreign_reader_dereferences() {
        let seg = ShmAuthSegment::create(1).expect("create");
        let raw = raw_bytes(seg.id());
        assert!(
            raw.len() >= SEGMENT_BYTES,
            "size_of::<ShmTransportMetadata>()"
        );
        assert_eq!(u64_at(&raw, 0), 1, "one protocol");
        assert_eq!(u64_at(&raw, 16), SHM_VERSION);
        assert_eq!(u32_at(&raw, 24), POSIX_PROTOCOL_ID);
        // The slot AFTER the one wz declares must be zero, not a second id: a reader takes
        // `protocols[..id_count]`, so a stray non-zero here would be invisible to us and
        // meaningful to a peer that read a larger count.
        assert_eq!(u32_at(&raw, 28), 0);
        // The counters start at byte 1048, straight after the protocol array.
        seg.counter(0).store(0xABCD, Ordering::SeqCst);
        assert_eq!(u32_at(&raw_bytes(seg.id()), 1048), 0xABCD);
    }

    /// A peer's list is read back as the protocols its segment advertises, which for a segment
    /// this node made is the one protocol it declares.
    #[test]
    fn a_peers_protocol_list_is_read_back_from_its_segment() {
        let seg = ShmAuthSegment::create(7).expect("create");
        assert_eq!(
            open_peer_protocols(seg.id()),
            Some(vec![POSIX_PROTOCOL_ID]),
            "the one protocol the segment declares"
        );
    }

    /// A segment lists the protocols it was created with, and refuses a list longer than its slots
    /// rather than writing past them.
    #[test]
    fn a_segment_lists_the_protocols_it_was_created_with() {
        let seg = ShmAuthSegment::create_listing(9, &[POSIX_PROTOCOL_ID, 100500]).expect("create");
        assert_eq!(
            open_peer_protocols(seg.id()),
            Some(vec![POSIX_PROTOCOL_ID, 100500]),
            "the ids, in the order given"
        );
        let too_many: Vec<u32> = (0..=PROTOCOL_SLOTS as u32).collect();
        assert_eq!(
            ShmAuthSegment::create_listing(9, &too_many)
                .err()
                .map(|e| e.kind()),
            Some(io::ErrorKind::InvalidInput),
            "a list longer than the array is refused, not truncated"
        );
    }

    /// A list that cannot be trusted is UNKNOWN, not empty: a version this node does not speak and
    /// a count past the array both read as `None`.
    #[test]
    fn a_list_that_cannot_be_trusted_reads_as_unknown() {
        let seg = ShmAuthSegment::create(8).expect("create");
        let mut peer = peer_mapping(seg.id());
        peer.id_count = PROTOCOL_SLOTS as u64 + 1;
        assert_eq!(
            open_peer_protocols(seg.id()),
            None,
            "a count past the array is a list this node does not read"
        );
        peer.id_count = 1;
        peer.version = SHM_VERSION + 1;
        assert_eq!(
            open_peer_protocols(seg.id()),
            None,
            "a segment of another version is not read, as its challenge is not"
        );
        assert_eq!(
            open_peer_protocols(u32::MAX),
            None,
            "a segment that does not exist is unknown"
        );
    }

    /// A version mismatch reads as "no SHM", not as an error: the arm that keeps a benign upgrade
    /// skew from dropping sessions.
    #[test]
    fn a_version_mismatch_reads_as_no_shm() {
        let seg = ShmAuthSegment::create(42).expect("create");
        peer_mapping(seg.id()).version = SHM_VERSION + 1;
        assert_eq!(open_peer_challenge(seg.id()), None);
    }

    /// An id nobody published reads as "no SHM" rather than panicking.
    #[test]
    fn an_unknown_segment_id_reads_as_no_shm() {
        assert_eq!(open_peer_challenge(0xFFFF_FFFE), None);
    }

    /// One counter id per band, distinct, so a handoff that lowered the wrong band's counter, or
    /// read the ids in the wrong order, cannot pass.
    const BAND_IDS: [u16; SHM_PRIORITY_BANDS] = [40, 41, 42, 43, 44, 45, 46, 47];

    /// THE ACKNOWLEDGEMENT, on real shared-memory bytes: `on_rx(band)` lowers exactly the counter
    /// the peer named for that band by one, and no other.
    #[test]
    fn a_handoff_lowers_exactly_the_counter_named_for_the_band() {
        let peer = ShmAuthSegment::create(1).expect("create the peer's segment");
        for id in BAND_IDS {
            peer.counter(id).store(3, Ordering::SeqCst);
        }
        let handoff = PeerHandoff::open(peer.id(), &BAND_IDS).expect("open the handoff");

        handoff.on_rx(5);
        assert_eq!(
            peer.counter(BAND_IDS[5]).load(Ordering::SeqCst),
            2,
            "band 5's counter"
        );
        for (band, id) in BAND_IDS.into_iter().enumerate() {
            if band != 5 {
                assert_eq!(
                    peer.counter(id).load(Ordering::SeqCst),
                    3,
                    "band {band} was not touched"
                );
            }
        }
        handoff.on_rx(2);
        handoff.on_rx(5);
        assert_eq!(peer.counter(BAND_IDS[2]).load(Ordering::SeqCst), 2);
        assert_eq!(peer.counter(BAND_IDS[5]).load(Ordering::SeqCst), 1);
    }

    /// A counter already at zero stays at zero. Upstream's decrement wraps, and a wrapped counter
    /// reads as four billion, so the sender would keep every buffer for ever.
    #[test]
    fn a_counter_at_zero_stays_at_zero() {
        let peer = ShmAuthSegment::create(1).expect("create the peer's segment");
        peer.counter(BAND_IDS[5]).store(1, Ordering::SeqCst);
        let handoff = PeerHandoff::open(peer.id(), &BAND_IDS).expect("open the handoff");
        for _ in 0..3 {
            handoff.on_rx(5);
        }
        assert_eq!(
            peer.counter(BAND_IDS[5]).load(Ordering::SeqCst),
            0,
            "one acknowledgement owed and three given: it stops at zero"
        );
    }

    /// A band past the eight priorities holds no counter, and lowers nothing.
    #[test]
    fn a_band_past_the_priorities_lowers_nothing() {
        let peer = ShmAuthSegment::create(1).expect("create the peer's segment");
        for id in BAND_IDS {
            peer.counter(id).store(3, Ordering::SeqCst);
        }
        let handoff = PeerHandoff::open(peer.id(), &BAND_IDS).expect("open the handoff");
        handoff.on_rx(SHM_PRIORITY_BANDS);
        handoff.on_rx(usize::MAX);
        for id in BAND_IDS {
            assert_eq!(peer.counter(id).load(Ordering::SeqCst), 3);
        }
    }

    /// A counter id past the array opens no handoff, as upstream's `ShmRXCounterLease::new`
    /// refuses it: an id from a peer is an index into memory this node writes.
    #[test]
    fn a_counter_id_past_the_array_opens_no_handoff() {
        let peer = ShmAuthSegment::create(1).expect("create the peer's segment");
        let mut ids = BAND_IDS;
        ids[3] = COUNTER_SLOTS as u16;
        assert!(PeerHandoff::open(peer.id(), &ids).is_none());
        ids[3] = COUNTER_SLOTS as u16 - 1;
        assert!(
            PeerHandoff::open(peer.id(), &ids).is_some(),
            "the last counter is inside the array"
        );
    }

    /// A peer segment that is missing, or carries another version, opens no handoff: the same
    /// reading `open_peer_challenge` gives it.
    #[test]
    fn a_missing_or_foreign_version_segment_opens_no_handoff() {
        assert!(PeerHandoff::open(0xFFFF_FFFE, &BAND_IDS).is_none());

        let peer = ShmAuthSegment::create(1).expect("create the peer's segment");
        peer_mapping(peer.id()).version = SHM_VERSION + 1;
        assert!(PeerHandoff::open(peer.id(), &BAND_IDS).is_none());
    }

    /// The authenticator the session is handed opens the handoff through the trait the
    /// establishment calls, and the object it returns is the one that lowers the counter.
    #[test]
    fn the_authenticator_opens_a_handoff_through_the_trait() {
        let peer = ShmAuthSegment::create(1).expect("create the peer's segment");
        peer.counter(BAND_IDS[5]).store(2, Ordering::SeqCst);
        let a = PosixShmAuthenticator::new().expect("authenticator");
        let handoff = a
            .open_peer_handoff(peer.id(), &BAND_IDS)
            .expect("the peer's counters are not refused")
            .expect("the peer's counters open");
        handoff.on_rx(5);
        assert_eq!(peer.counter(BAND_IDS[5]).load(Ordering::SeqCst), 1);
    }

    /// zenoh 1.10.2 refuses the link on a `Handoff channel creation error`, so a segment this node
    /// cannot map answers `Err` and not "no handoff".
    #[test]
    fn counters_in_a_segment_that_cannot_be_mapped_are_refused() {
        let a = PosixShmAuthenticator::new().expect("authenticator");
        assert!(a.open_peer_handoff(u32::MAX - 1, &BAND_IDS).is_err());
    }

    /// The authenticator draws a challenge that is neither shared nor derived, and exposes the same
    /// pair its own segment holds.
    #[test]
    fn the_authenticator_publishes_its_own_segment() {
        let a = PosixShmAuthenticator::new().expect("authenticator");
        assert_eq!(
            a.open_peer_challenge(a.local_segment_id()),
            Some(a.local_challenge()),
            "its own segment is openable by its own id"
        );
        let b = PosixShmAuthenticator::new().expect("second authenticator");
        assert_ne!(a.local_segment_id(), b.local_segment_id(), "distinct ids");
        assert_ne!(
            a.local_challenge(),
            b.local_challenge(),
            "distinct challenges: a shared or counter-derived one would make the exchange \
             decorative"
        );
    }

    // ---- the node as a SENDER ----------------------------------------------------------------

    /// A segment and a transmit handoff leased from it.
    fn a_handoff() -> (Arc<ShmAuthSegment>, PosixTxHandoff) {
        let segment = Arc::new(ShmAuthSegment::create(7).expect("create a segment"));
        let tx = PosixTxHandoff::new(Arc::clone(&segment)).expect("a band of counters is free");
        (segment, tx)
    }

    /// The serialized descriptor of a buffer a receiver is about to be sent: the reference is taken
    /// for it, as production takes it when it serializes the descriptor.
    fn sent_descriptor(
        buffer: &crate::shm_buffer::IssuedBuffer,
    ) -> (wz_session_core::extshm::ShmDescriptor, Vec<u8>) {
        let wire = buffer.wire_reference();
        let descriptor = wire.descriptor();
        wire.commit();
        let bytes = wz_session_core::extshm::encode_shm_descriptor(&descriptor);
        (descriptor, bytes)
    }

    /// A handoff holds the reactor that polls it for as long as it lives, as upstream's handoff
    /// registers with its reactor when it is made. Turned red by a handoff made without its hold.
    #[test]
    fn a_handoff_holds_the_reactor_while_it_lives() {
        let (_segment, tx) = a_handoff();
        assert!(
            crate::shm_buffer::REACTOR.running(),
            "the handoff's poll has a thread"
        );
        drop(tx);
    }

    /// A handoff leases one counter per band, each distinct and zero however it was left, and its
    /// counters are the next to be leased once it lets go of them.
    #[test]
    fn a_handoff_leases_a_band_of_distinct_zeroed_counters_and_returns_them() {
        let segment = Arc::new(ShmAuthSegment::create(7).expect("create a segment"));
        // Leave dirt in the counters a lease will draw, which a lease must zero.
        for id in 0..(2 * SHM_PRIORITY_BANDS as u16) {
            segment.counter(id).store(99, Ordering::SeqCst);
        }
        let first = PosixTxHandoff::new(Arc::clone(&segment)).expect("first lease");
        let second = PosixTxHandoff::new(Arc::clone(&segment)).expect("second lease");
        let (a, b) = (first.counters(), second.counters());
        let all: std::collections::BTreeSet<u16> = a.iter().chain(b.iter()).copied().collect();
        assert_eq!(all.len(), 2 * SHM_PRIORITY_BANDS, "no counter leased twice");
        assert!(
            a.iter()
                .chain(b.iter())
                .all(|&id| segment.counter(id).load(Ordering::SeqCst) == 0),
            "a lease zeroes what the last holder left"
        );

        drop(first);
        let third = PosixTxHandoff::new(Arc::clone(&segment)).expect("third lease");
        let mut reused = third.counters();
        let mut returned = a;
        reused.sort_unstable();
        returned.sort_unstable();
        assert_eq!(
            reused, returned,
            "the counters a handoff let go of are the next leased"
        );
    }

    /// The segment holds counters for 351 sessions of eight bands and no more: the 352nd is told
    /// there are none, and a lease that is let go of serves it.
    #[test]
    fn the_counters_serve_351_sessions_and_then_none() {
        let segment = Arc::new(ShmAuthSegment::create(7).expect("create a segment"));
        let mut held: Vec<PosixTxHandoff> = (0..COUNTER_SLOTS / SHM_PRIORITY_BANDS)
            .map(|_| PosixTxHandoff::new(Arc::clone(&segment)).expect("a band is free"))
            .collect();
        assert_eq!(held.len(), 351);
        assert!(
            PosixTxHandoff::new(Arc::clone(&segment)).is_none(),
            "the segment has no band left to lease"
        );
        held.pop();
        assert!(
            PosixTxHandoff::new(Arc::clone(&segment)).is_some(),
            "a session that ended gives its counters back"
        );
    }

    /// EVERY slice of a message that left is counted against its band's counter, a chunk this node
    /// can keep confirmed and one it cannot alike, and a peer that lowers the counter once per
    /// slice brings it back to zero.
    #[test]
    fn every_slice_is_counted_and_the_peers_acknowledgements_bring_it_back() {
        let (segment, tx) = a_handoff();
        let counter = segment.counter(tx.counters()[3]);
        let buffer = crate::shm_buffer::IssuedBuffer::alloc(16).expect("alloc");
        let (_, chunk) = sent_descriptor(&buffer);

        let mut transaction = tx.begin(3);
        transaction.on_tx(&chunk);
        // A descriptor that does not parse names no chunk to keep, and is still a slice sent.
        transaction.on_tx(&[0xff, 0xff]);
        assert_eq!(
            counter.load(Ordering::SeqCst),
            2,
            "both slices are declared"
        );
        transaction.commit();
        assert_eq!(
            counter.load(Ordering::SeqCst),
            2,
            "committing counts nothing more"
        );
        assert_eq!(
            tx.inner.holds(),
            1,
            "the chunk that parsed is kept confirmed, the one that did not keeps nothing"
        );
        assert_eq!(
            segment.counter(tx.counters()[2]).load(Ordering::SeqCst),
            0,
            "another band's counter is not touched"
        );

        counter.fetch_sub(2, Ordering::SeqCst);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    /// A message that did not leave is given back: nothing is counted against a peer that will
    /// never lower the counter for it, and nothing is kept confirmed.
    #[test]
    fn a_message_that_did_not_leave_is_given_back() {
        let (segment, tx) = a_handoff();
        let counter = segment.counter(tx.counters()[0]);
        let buffer = crate::shm_buffer::IssuedBuffer::alloc(16).expect("alloc");
        let (_, chunk) = sent_descriptor(&buffer);
        {
            let mut transaction = tx.begin(0);
            transaction.on_tx(&chunk);
            assert_eq!(counter.load(Ordering::SeqCst), 1);
            // Dropped without being committed: the send failed.
        }
        assert_eq!(
            counter.load(Ordering::SeqCst),
            0,
            "the count was given back"
        );
        assert!(
            tx.inner.queues[0].0.lock().is_empty(),
            "and nothing is kept for a message that never left"
        );
    }

    /// A handoff belongs to a link, and a link that lets go of it lets go of every chunk it kept
    /// and returns its counters to the segment: a count its peer never lowered cannot hold the
    /// chunks of a later peer, whose lease starts at zero.
    #[test]
    fn a_handoff_that_is_let_go_of_lets_go_of_what_it_kept_and_returns_its_counters() {
        let (segment, tx) = a_handoff();
        let ids = tx.counters();
        let buffer = crate::shm_buffer::IssuedBuffer::alloc(16).expect("alloc");
        let (_, chunk) = sent_descriptor(&buffer);
        let mut transaction = tx.begin(5);
        transaction.on_tx(&chunk);
        transaction.commit();
        assert_eq!(segment.counter(ids[5]).load(Ordering::SeqCst), 1);
        assert_eq!(tx.inner.queues[5].0.lock().len(), 1);

        // What the handoff kept lives in its inner state; when that is gone so is every entry of
        // its queues, each of which holds a chunk confirmed.
        let inner = Arc::downgrade(&tx.inner);
        drop(tx);
        assert!(
            inner.upgrade().is_none(),
            "nothing else holds what the handoff kept"
        );
        let later = PosixTxHandoff::new(Arc::clone(&segment)).expect("a band is free");
        assert_eq!(
            later.counters(),
            ids,
            "the counters it returned are leased next"
        );
        assert_eq!(
            segment.counter(ids[5]).load(Ordering::SeqCst),
            0,
            "and start at zero however the last peer left them"
        );
    }

    /// A poll reaches every handoff that lives, past one its session let go of, and answers whether
    /// any keeps a chunk its receiver has not acknowledged: what the reactor ticks on for. Turned
    /// red by a walk that ends at a handoff let go of, or an answer read off the last one alone.
    #[test]
    fn a_poll_reaches_the_handoffs_on_either_side_of_one_let_go_of() {
        let (first_segment, first) = a_handoff();
        let (_gone_segment, gone) = a_handoff();
        let (last_segment, last) = a_handoff();
        for tx in [&first, &last] {
            let mut transaction = tx.begin(2);
            transaction.on_tx(&[0xff, 0xff]);
            transaction.commit();
        }
        drop(gone);
        let kept = |tx: &PosixTxHandoff| tx.inner.queues[2].0.lock().len();
        assert!(poll_tx_handoffs(), "two slices nobody acknowledged");
        assert_eq!((kept(&first), kept(&last)), (1, 1));

        let acknowledge = |segment: &ShmAuthSegment, tx: &PosixTxHandoff| {
            segment
                .counter(tx.counters()[2])
                .fetch_sub(1, Ordering::SeqCst);
        };
        acknowledge(&last_segment, &last);
        assert!(poll_tx_handoffs(), "the first keeps its slice still");
        assert_eq!((kept(&first), kept(&last)), (1, 0));
        acknowledge(&first_segment, &first);
        poll_tx_handoffs();
        assert_eq!((kept(&first), kept(&last)), (0, 0));
    }

    /// A band answers its first slice kept, which wakes the reactor, and no later one while it
    /// keeps any: a poll is due already. Turned red by a wake left out, whose chunk no poll lets
    /// go of, or one made for every message.
    #[test]
    fn a_band_answers_the_first_slice_it_keeps() {
        let counter = AtomicU32::new(2);
        let band = Unacknowledged::new();
        assert!(!band.keep(Vec::new()), "a message of no slice keeps none");
        assert!(band.keep(vec![None]));
        assert!(!band.keep(vec![None]));
        assert!(band.let_go(&counter), "neither is acknowledged");
        counter.store(0, Ordering::SeqCst);
        assert!(!band.let_go(&counter));
        assert!(band.keep(vec![None]), "the first after the band emptied");
    }

    /// Only the sender's handoff keeps a chunk once its owner let go of it, and only until its
    /// receiver has acknowledged it: a poll before the counter is lowered lets go of nothing, and
    /// one after it of the chunk. Turned red by a poll that reads the counter wrong, or keeps an
    /// entry of the queue past it.
    #[test]
    fn a_chunk_is_kept_until_the_peer_acknowledges_it_and_not_after() {
        let (segment, tx) = a_handoff();
        let buffer = crate::shm_buffer::IssuedBuffer::alloc(16).expect("alloc");
        let (_, chunk) = sent_descriptor(&buffer);
        let mut transaction = tx.begin(3);
        transaction.on_tx(&chunk);
        transaction.commit();
        drop(buffer);

        poll_tx_handoffs();
        assert_eq!(
            tx.inner.holds(),
            1,
            "a chunk its peer has not acknowledged is kept"
        );

        segment
            .counter(tx.counters()[3])
            .fetch_sub(1, Ordering::SeqCst);
        poll_tx_handoffs();
        assert_eq!(tx.inner.holds(), 0, "the acknowledged chunk is let go of");
    }
}

/// The poll of a band beside the send that counts and keeps its slices, under every schedule of
/// the two.
#[cfg(all(test, feature = "model"))]
mod poll_searches {
    use std::sync::atomic::{AtomicU32, Ordering};

    use wz_host_sync::model;

    use super::Unacknowledged;

    /// A slice its receiver has not acknowledged is kept by a poll that runs beside its send,
    /// wherever the poll stands as the slice is counted and kept: one let go of there is memory the
    /// receiver may still read as its next writer fills it. Turned red by a poll that reads the
    /// counter before it takes the queue.
    #[test]
    fn a_poll_beside_a_send_keeps_the_slice_nobody_acknowledged() {
        model::check(|| {
            let counter = AtomicU32::new(0);
            let band = Unacknowledged::new();
            model::scope(|scope| {
                scope.spawn(|| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    band.keep(vec![None]);
                });
                band.let_go(&counter);
            });
            assert_eq!(
                band.0.lock().len(),
                1,
                "a slice counted and not acknowledged is kept"
            );
        });
    }
}
