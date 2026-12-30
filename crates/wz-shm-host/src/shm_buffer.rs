// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The engine's buffers of shared memory: the one implementation of the seams a message is sent
//! from ([`ShmSendBuffer`], [`ShmReservation`]) over `zenoh-shm`'s buffer, `ShmBufInner`,
//! whoever holds it (`docs/shm-transport.md`, section 6).
//!
//! * [`ShmBufHolder`] is what holds a buffer: the buffer itself (one the reader of the process
//!   handed up), a buffer and the provider that issued it ([`IssuedBuffer`]), or a host's own
//!   value that owns one (the top crate's slice of a `ZBytes`).
//! * [`ShmBuffer`] is a holder as the engine sends it, and says what a receiver of the sending
//!   session is handed ([`ReceiverView`]).
//! * [`IssuedBuffer`] is the owner of a buffer a provider of this process issued, which the C ABI
//!   and the engine's own callers allocate.
//!
//! The reference a sender takes for a remote receiver is counted in the buffer's own header and
//! given back when the frame is not sent, exactly as upstream's codec does
//! (`commons/zenoh-codec/src/core/zbuf.rs` @ `unsafe { shmb.inc_ref_count() };`).
//!
//! ## A provider outlives the last owner of its buffers while a receiver holds one
//!
//! Upstream's provider reclaims every metadata slot it issued when it drops, so a buffer whose
//! descriptor is still on its way, or still held by a receiver, turns stale under it
//! (`commons/zenoh-shm/src/metadata/allocated_descriptor.rs` @
//! `impl Drop for AllocatedMetadataDescriptor {`). A publisher that lets go of its buffer and
//! of the provider the moment the put returns would then lose the message. An [`IssuedBuffer`]
//! holds its provider, and one that drops while some receiver still holds a reference of its
//! buffer leaves the provider with the process, which lets go of it once the header says every
//! receiver has let go, or that the watchdog gave up on them: at once when the last holder in this
//! process lets go, and on the reactor's clock ([`REACTOR_INTERVAL`]) for a holder in another
//! process. The same reactor polls the handoff counters of the transport.

use std::any::Any;
use std::cell::Cell;
use std::io;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wz_host_sync::std_thread::StdThread;
use wz_host_sync::{Condvar, Mutex, ThreadRole};
use wz_session_core::extshm::{ShmDescriptor, ShmReservation, ShmSendBuffer, ShmSendHandle};
use wz_session_core::link::{RxBytes, RxStorage, ShmChunkView};
use zenoh_core::Wait;
use zenoh_shm::api::protocol_implementations::posix::posix_shm_provider_backend::PosixShmProviderBackend;
use zenoh_shm::api::provider::memory_layout::MemoryLayout;
use zenoh_shm::api::provider::shm_provider::{
    ConstBool, Defragment, GarbageCollect, JustAlloc, ShmProvider, ShmProviderBuilder,
};
use zenoh_shm::api::provider::shm_provider_backend::ShmProviderBackend;
use zenoh_shm::api::provider::types::AllocAlignment;
use zenoh_shm::metadata::descriptor::MetadataDescriptor;
use zenoh_shm::{HeaderState, ShmBufInfo, ShmBufInner};

use crate::shm_reader::ReceivedBuffer;

/// The room a pool of one buffer needs beside the buffer: the allocator of the default backend
/// (talc) claims part of its arena for its own bins and spends a header on each chunk, so a pool
/// of exactly the buffer's size could not serve it.
const SINGLE_BUFFER_POOL_HEADROOM: usize = 4096;

/// Make the shared-memory subsystem of the process now, as upstream's `init` mode does when a
/// session opens (`commons/zenoh-shm/src/init.rs` @ `pub fn init() {`); otherwise the first buffer
/// the process allocates or reads makes it.
pub fn init() {
    zenoh_shm::init::init();
}

/// What holds a buffer of shared memory the engine sends.
pub trait ShmBufHolder: Send + Sync + 'static {
    /// The buffer.
    fn buffer(&self) -> &ShmBufInner;

    /// The holder itself, for a host that gets its own value back out of a view.
    fn as_any(&self) -> &dyn Any;
}

impl ShmBufHolder for ShmBufInner {
    fn buffer(&self) -> &ShmBufInner {
        self
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The bytes `buffer` holds.
fn bytes_of(buffer: &ShmBufInner) -> &[u8] {
    AsRef::<[u8]>::as_ref(buffer)
}

/// The descriptor that names `buffer` on the wire. It takes no reference: one that goes on the
/// wire is built through a reservation, which takes the reference the receiver gives back.
pub fn descriptor_of(buffer: &ShmBufInner) -> ShmDescriptor {
    let info = &buffer.info;
    ShmDescriptor {
        data_len: u32::try_from(info.data_len.get()).unwrap_or(u32::MAX),
        metadata_id: info.metadata.id,
        metadata_index: info.metadata.index,
        generation: info.generation,
    }
}

/// What a receiver of the session that sends a buffer is handed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiverView {
    /// The holder itself, without a reference of its own: the top crate hands its application the
    /// buffer it gave, as upstream hands a subscriber of the same session the same `ZBytes`.
    Shared,
    /// A holder of its own, with a reference and a confirmation of its own, as a remote receiver
    /// holds one: the owner is no longer the only holder while the view lives (the zenoh-c ABI's
    /// local delivery, measured against the real library).
    Held,
    /// The bytes: the buffer is the transport's (a copy made only to cross the links) or one a
    /// forwarder holds to send on.
    Bytes,
}

/// The view of `buffer` a receiver holds as its own: a clone, which takes a reference and a
/// confirmation of its own and gives both back when the last range of the view drops.
fn held_view(buffer: &ShmBufInner) -> Option<RxBytes> {
    ReceivedBuffer::new(Arc::new(buffer.clone())).view()
}

/// A buffer of shared memory as the engine sends it.
pub struct ShmBuffer {
    holder: Arc<dyn ShmBufHolder>,
    view: ReceiverView,
    /// Whether the holder is an [`IssuedBuffer`] its owner gave up to this handle
    /// ([`IssuedBuffer::into_send_handle`]): the owner's reference is then the put's to hand on.
    given_up: bool,
}

impl ShmBuffer {
    /// `holder`'s buffer, whose receivers in the sending session are handed `view`.
    pub fn new(holder: Arc<dyn ShmBufHolder>, view: ReceiverView) -> Self {
        Self {
            holder,
            view,
            given_up: false,
        }
    }

    /// The owner its caller gave up to this handle, whose references a put plans and hands on.
    fn given_up(&self) -> Option<&IssuedBuffer> {
        if !self.given_up {
            return None;
        }
        self.holder.as_any().downcast_ref::<IssuedBuffer>()
    }

    /// What holds the buffer.
    pub fn holder(&self) -> &Arc<dyn ShmBufHolder> {
        &self.holder
    }

    /// The handle a staged message carries.
    pub fn into_handle(self) -> ShmSendHandle {
        ShmSendHandle::new(Arc::new(self))
    }
}

impl ShmSendBuffer for ShmBuffer {
    fn bytes(&self) -> &[u8] {
        bytes_of(self.holder.buffer())
    }

    fn protocol(&self) -> u32 {
        self.holder.buffer().protocol()
    }

    fn receiver_view(&self) -> Option<RxBytes> {
        match self.view {
            ReceiverView::Shared => SharedView::view(Arc::clone(&self.holder)),
            ReceiverView::Held => {
                let view = held_view(self.holder.buffer())?;
                // The view took a reference of its own; one the plan holds for the session's own
                // subscribers is its in place, so the header counts the view once.
                if self.given_up().is_some_and(IssuedBuffer::draw) {
                    give_back(self.holder.buffer());
                }
                Some(view)
            }
            // `None` is what the engine hands the bytes for.
            ReceiverView::Bytes => None,
        }
    }

    fn reserve_for_receiver(self: Arc<Self>) -> Box<dyn ShmReservation> {
        let drawn = match self.given_up() {
            Some(issued) => {
                let drawn = issued.draw();
                debug_assert!(
                    drawn || !issued.is_planned(),
                    "a put took more references than it planned"
                );
                drawn
            }
            None => false,
        };
        if !drawn {
            // SAFETY: the reference taken here is the receiver's, given back by that receiver
            // when it lets go, or by the reservation when the frame is not sent.
            unsafe { self.holder.buffer().inc_ref_count() };
        }
        Box::new(HeldReference {
            holder: Arc::clone(&self.holder),
            committed: false,
            drawn,
        })
    }

    fn plan_receivers(&self, uses: usize) {
        if let Some(issued) = self.given_up() {
            issued.plan(uses);
        }
    }

    fn planned_out(&self) -> bool {
        self.given_up().is_some_and(IssuedBuffer::planned_out)
    }
}

/// What a receiver's bytes keep of a buffer, which the last call that reads them may let go of while
/// the bytes stand: the one body of that, whatever the bytes are of ([`let_go`]).
pub(crate) struct UntilLastCall<T> {
    value: ManuallyDrop<T>,
    let_go: AtomicBool,
}

impl<T> UntilLastCall<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            value: ManuallyDrop::new(value),
            let_go: AtomicBool::new(false),
        }
    }

    pub(crate) fn get(&self) -> &T {
        debug_assert!(
            !self.let_go.load(Ordering::Relaxed),
            "a buffer's bytes are read after they let go of it"
        );
        &self.value
    }

    /// Drop the value now. A second call does nothing.
    ///
    /// # Safety
    /// Nothing reads the value through this again ([`Self::get`]), nor anything it lent.
    pub(crate) unsafe fn let_go(&self) {
        if !self.let_go.swap(true, Ordering::Relaxed) {
            // SAFETY: the value is read out once, by the swap; no drop runs on it after, and the
            // caller says nothing reads it.
            drop(unsafe { core::ptr::read(&*self.value) });
        }
    }
}

impl<T> Drop for UntilLastCall<T> {
    fn drop(&mut self) {
        // SAFETY: `self` is being dropped, so nothing reads the value after.
        unsafe { self.let_go() };
    }
}

/// Have `view` let go of the buffer of shared memory it is, once its receiver holds the buffer by a
/// value of its own (a clone of [`ReceivedBuffer::buffer`], or what [`SharedView::holder`] gave): that
/// value is then the buffer's one holder in this process, unless its sender kept another, as upstream
/// moves the message there. Bytes another holds as well, and bytes of any other storage, are left as
/// they are.
///
/// # Safety
/// Neither `view` nor any bytes of it are read after: the engine told the call it handed them in as
/// the last that reads them (`wz_session_core::sink::LastCall`).
pub unsafe fn let_go(view: &RxBytes) {
    if !view.is_sole() {
        return;
    }
    let Some((storage, _)) = view.host_storage() else {
        return;
    };
    if let Some(received) = storage.downcast_ref::<ReceivedBuffer>() {
        // SAFETY: the caller's, and no other bytes share the storage.
        unsafe { received.held().let_go() };
    } else if let Some(shared) = storage.downcast_ref::<SharedView>() {
        // SAFETY: as above.
        unsafe { shared.holder.let_go() };
    }
}

/// A holder handed to a receiver of the session that sent it, without a reference of its own.
pub struct SharedView {
    holder: UntilLastCall<Arc<dyn ShmBufHolder>>,
}

impl SharedView {
    fn view(holder: Arc<dyn ShmBufHolder>) -> Option<RxBytes> {
        let len = bytes_of(holder.buffer()).len();
        let holder = UntilLastCall::new(holder);
        RxBytes::shared(Arc::new(Self { holder }), 0..len)
    }

    /// What holds the buffer: a host gets its own value back out of it.
    pub fn holder(&self) -> &Arc<dyn ShmBufHolder> {
        self.holder.get()
    }
}

impl RxStorage for SharedView {
    fn as_slice(&self) -> &[u8] {
        bytes_of(self.holder().buffer())
    }

    fn shm_chunk(&self) -> Option<&dyn ShmChunkView> {
        Some(self)
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

impl ShmChunkView for SharedView {
    /// The buffer is the sender's as much as this receiver's, so it is the only holder exactly
    /// when its header counts one.
    fn is_unique(&self) -> bool {
        self.holder().buffer().ref_count() == 1
    }

    /// Never written through: the sender holds the same buffer.
    fn writable_ptr(&self) -> Option<*mut u8> {
        None
    }
}

/// Give back the reference a reservation took for a receiver that was never sent it.
fn give_back(buffer: &ShmBufInner) {
    // SAFETY: the reference the reservation took, and nobody was sent it.
    unsafe { buffer.release_reference() };
}

/// The reference [`ShmSendBuffer::reserve_for_receiver`] took, owning its buffer so that it may
/// outlive the handle it was taken from.
struct HeldReference {
    holder: Arc<dyn ShmBufHolder>,
    committed: bool,
    /// Whether the reference is one a plan held ([`IssuedBuffer::draw`]): one not sent goes back
    /// to the plan, not to the header, so a later leg of the same put is handed it.
    drawn: bool,
}

impl ShmReservation for HeldReference {
    fn descriptor(&self) -> ShmDescriptor {
        descriptor_of(self.holder.buffer())
    }

    fn commit(mut self: Box<Self>) {
        self.committed = true;
    }
}

impl Drop for HeldReference {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        match self.holder.as_any().downcast_ref::<IssuedBuffer>() {
            Some(issued) if self.drawn => issued.restore(),
            _ => give_back(self.holder.buffer()),
        }
    }
}

/// One reference taken for a receiver of a buffer the caller holds, and the descriptor that
/// carries it: build the frame from [`Self::descriptor`], send it, and [`Self::commit`] once the
/// frame is on its way; dropped any other way, it gives the reference back.
pub struct WireReference<'a> {
    buffer: &'a ShmBufInner,
    committed: bool,
}

impl<'a> WireReference<'a> {
    /// Take one reference of `buffer` for a receiver.
    pub fn take(buffer: &'a ShmBufInner) -> Self {
        // SAFETY: the reference is the receiver's, or given back when this drops uncommitted.
        unsafe { buffer.inc_ref_count() };
        Self {
            buffer,
            committed: false,
        }
    }

    /// The descriptor this reference is for.
    pub fn descriptor(&self) -> ShmDescriptor {
        descriptor_of(self.buffer)
    }

    /// The frame carrying the descriptor has been handed to the link, so the receiver owns the
    /// reference and gives it back when it lets go.
    pub fn commit(mut self) {
        self.committed = true;
    }
}

impl ShmReservation for WireReference<'_> {
    fn descriptor(&self) -> ShmDescriptor {
        WireReference::descriptor(self)
    }

    fn commit(self: Box<Self>) {
        WireReference::commit(*self);
    }
}

impl Drop for WireReference<'_> {
    fn drop(&mut self) {
        if !self.committed {
            give_back(self.buffer);
        }
    }
}

/// What the publish legs of a session ask of a buffer a message is sent from: the bytes it holds
/// (for a peer that cannot map the segment), the protocol its provider reads it through, the
/// reference one remote receiver gives back, and the view a receiver of the same session is
/// handed. A buffer the caller borrows ([`IssuedBuffer`]) and one a staged message owns
/// ([`ShmSendHandle`]) are sent by the same legs.
pub trait ShmPublishable {
    /// The shared-memory protocol the buffer belongs to; see [`ShmSendBuffer::protocol`].
    fn protocol(&self) -> u32;

    /// The bytes the buffer holds.
    fn bytes(&self) -> &[u8];

    /// Take the reference one remote receiver will give back, and the descriptor naming it. The
    /// reference goes back unless the reservation is committed.
    fn reserve(&self) -> Box<dyn ShmReservation + '_>;

    /// The buffer as a receiver of this session holds it; see [`ShmSendBuffer::receiver_view`].
    fn receiver_view(&self) -> Option<RxBytes>;
}

impl<T: ShmPublishable + ?Sized> ShmPublishable for Arc<T> {
    fn protocol(&self) -> u32 {
        (**self).protocol()
    }

    fn bytes(&self) -> &[u8] {
        (**self).bytes()
    }

    fn reserve(&self) -> Box<dyn ShmReservation + '_> {
        (**self).reserve()
    }

    fn receiver_view(&self) -> Option<RxBytes> {
        (**self).receiver_view()
    }
}

impl ShmPublishable for ShmSendHandle {
    fn protocol(&self) -> u32 {
        ShmSendHandle::protocol(self)
    }

    fn bytes(&self) -> &[u8] {
        ShmSendHandle::bytes(self)
    }

    fn reserve(&self) -> Box<dyn ShmReservation + '_> {
        self.reserve_for_receiver()
    }

    fn receiver_view(&self) -> Option<RxBytes> {
        ShmSendHandle::receiver_view(self)
    }
}

/// The owner of a buffer a provider of this process issued, and of a hold on that provider: what
/// a program writes its payload into and publishes by descriptor.
///
/// Dropping it gives back the references it still holds: the owner's, unless a put it was given
/// up to handed that on to a receiver. The provider goes with the last holder of it, unless some
/// receiver still holds a reference of this buffer, in which case the process keeps the provider
/// until the header says every receiver has let go (see the module docs).
pub struct IssuedBuffer {
    /// Given back by hand in `Drop`, before the provider can go: a provider that drops reclaims
    /// the slot, and a reference given back after that would be counted against whatever buffer
    /// the slot holds by then.
    buffer: ManuallyDrop<ShmBufInner>,
    provider: Option<Arc<dyn Any + Send + Sync>>,
    /// The references of the header this value gives back when it drops: the owner's, and those
    /// a put's plan took that no receiver was handed ([`Self::plan`]). None once the put handed
    /// every one on, the owner's among them.
    references: AtomicUsize,
    /// Whether a put this value was given up to planned its references: only then are they
    /// handed on ([`Self::draw`]).
    planned: AtomicBool,
}

impl IssuedBuffer {
    /// `buffer`, which `provider` issued.
    pub fn new(buffer: ShmBufInner, provider: Arc<dyn Any + Send + Sync>) -> Self {
        sweep_orphans();
        Self {
            buffer: ManuallyDrop::new(buffer),
            provider: Some(provider),
            references: AtomicUsize::new(1),
            planned: AtomicBool::new(false),
        }
    }

    /// A `len`-byte buffer in a pool of its own: a provider over the default POSIX backend, big
    /// enough for that one buffer. What a publisher that sends one buffer wants; a program that
    /// allocates many makes a provider and allocates from it. `len` must not be zero: upstream's
    /// `data_len` is a `NonZeroUsize`, and the descriptor carries it as a `u32`.
    pub fn alloc(len: usize) -> io::Result<Self> {
        if len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a buffer of shared memory is at least one byte (upstream's data_len is NonZero)",
            ));
        }
        u32::try_from(len).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a buffer of shared memory is at most u32::MAX bytes",
            )
        })?;
        let pool = len
            .checked_add(SINGLE_BUFFER_POOL_HEADROOM)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a buffer of shared memory too large",
                )
            })?;
        Self::alloc_from(&posix_pool(pool, 0)?, len, 0)
    }

    /// A `len`-byte buffer of `provider` at an alignment of `2^alignment_pow` bytes, allocated
    /// without collecting, as upstream's plain `alloc` is, and held with the provider.
    pub fn alloc_from<B>(
        provider: &Arc<ShmProvider<B>>,
        len: usize,
        alignment_pow: u8,
    ) -> io::Result<Self>
    where
        B: ShmProviderBackend + Send + Sync + 'static,
    {
        let buffer = provider
            .alloc(layout_of(len, alignment_pow)?)
            .wait()
            .map_err(|e| io::Error::other(e.to_string()))?
            .into_inner();
        Ok(Self::new(buffer, provider.clone()))
    }

    /// The buffer.
    pub fn buffer(&self) -> &ShmBufInner {
        &self.buffer
    }

    /// The bytes the buffer holds.
    pub fn bytes(&self) -> &[u8] {
        bytes_of(&self.buffer)
    }

    /// The buffer's length: what was asked for, which may be less than the chunk under it.
    pub fn len(&self) -> usize {
        self.bytes().len()
    }

    /// Whether the buffer is empty. It never is, and the method exists beside [`Self::len`].
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The address of the first byte, through which the buffer may be written while
    /// [`Self::is_unique`] holds. Valid for [`Self::len`] bytes for as long as `self` lives.
    pub fn as_mut_ptr(&self) -> *mut u8 {
        self.buffer.data_ptr()
    }

    /// Copy `bytes` into the buffer, truncated to its length.
    pub fn write(&mut self, bytes: &[u8]) {
        let target = AsMut::<[u8]>::as_mut(&mut *self.buffer);
        let n = bytes.len().min(target.len());
        target[..n].copy_from_slice(&bytes[..n]);
    }

    /// Whether this owner is the buffer's only holder, no descriptor of it in flight and no
    /// receiver holding it, and its provider has not given up on it: upstream's condition for a
    /// shared buffer to become writable again
    /// (`commons/zenoh-shm/src/api/buffer/zshmmut.rs` @ `impl TryFrom<&mut zshm> for &mut zshmmut {`).
    pub fn is_unique(&self) -> bool {
        self.buffer.is_writable()
    }

    /// The descriptor of this buffer, as a value; see [`descriptor_of`].
    pub fn descriptor(&self) -> ShmDescriptor {
        descriptor_of(&self.buffer)
    }

    /// The shared-memory protocol of the buffer: the id its provider's backend reports and its
    /// header carries, the one a receiver reads it through.
    pub fn protocol(&self) -> u32 {
        self.buffer.protocol()
    }

    /// Take one reference for a receiver and the guard that carries it.
    pub fn wire_reference(&self) -> WireReference<'_> {
        WireReference::take(&self.buffer)
    }

    /// The buffer as a receiver in this process holds it: a reference of its own.
    pub fn receiver_view(&self) -> Option<RxBytes> {
        held_view(&self.buffer)
    }

    /// This buffer as a staged message carries it. Cheap: a clone of the `Arc`.
    pub fn send_handle(self: &Arc<Self>) -> ShmSendHandle {
        Self::into_send_handle(Arc::clone(self))
    }

    /// [`Self::send_handle`] for a caller that gives its `Arc` up: the handle is then a holder
    /// in its place and not beside it, so a receiver of the sending session handed the buffer
    /// after the handle is dropped holds it alone. When that `Arc` was the owner's last, the put
    /// the handle is sent by consumes the buffer: it hands the owner's reference on to its last
    /// receiver rather than taking one more ([`ShmSendBuffer::plan_receivers`]), as upstream's
    /// sender has let go of its message before the frame naming the buffer is written.
    pub fn into_send_handle(self: Arc<Self>) -> ShmSendHandle {
        match Arc::try_unwrap(self) {
            Ok(owned) => ShmBuffer {
                holder: Arc::new(owned),
                view: ReceiverView::Held,
                given_up: true,
            }
            .into_handle(),
            Err(shared) => {
                ShmBuffer::new(shared as Arc<dyn ShmBufHolder>, ReceiverView::Held).into_handle()
            }
        }
    }

    /// Take, for a put this value was given up to, the references beyond the owner's that `uses`
    /// receivers hold, all before the put writes its first frame: a receiver that lets go before
    /// a later frame is written then never leaves the header at none, which would give the chunk
    /// back to its provider while that frame still names it. Once, and nothing for no use.
    fn plan(&self, uses: usize) {
        if uses == 0 || self.planned.swap(true, Ordering::AcqRel) {
            return;
        }
        for _ in 1..uses {
            // SAFETY: each reference is one this value holds until a receiver is handed it, and
            // given back by `Drop` otherwise.
            unsafe { self.buffer.inc_ref_count() };
        }
        self.references.fetch_add(uses - 1, Ordering::AcqRel);
    }

    /// Hand one reference this value holds to a receiver: whether a plan left one to hand.
    fn draw(&self) -> bool {
        self.is_planned()
            && self
                .references
                .try_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                    held.checked_sub(1)
                })
                .is_ok()
    }

    /// Take back a reference [`Self::draw`] handed to a frame that was not sent.
    fn restore(&self) {
        self.references.fetch_add(1, Ordering::AcqRel);
    }

    /// Whether a put planned this value's references ([`Self::plan`]).
    fn is_planned(&self) -> bool {
        self.planned.load(Ordering::Acquire)
    }

    /// Whether a put planned this value's references and handed every one on.
    fn planned_out(&self) -> bool {
        self.is_planned() && self.references.load(Ordering::Acquire) == 0
    }
}

impl ShmBufHolder for IssuedBuffer {
    fn buffer(&self) -> &ShmBufInner {
        &self.buffer
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ShmPublishable for IssuedBuffer {
    fn protocol(&self) -> u32 {
        IssuedBuffer::protocol(self)
    }

    fn bytes(&self) -> &[u8] {
        IssuedBuffer::bytes(self)
    }

    fn reserve(&self) -> Box<dyn ShmReservation + '_> {
        Box::new(self.wire_reference())
    }

    fn receiver_view(&self) -> Option<RxBytes> {
        IssuedBuffer::receiver_view(self)
    }
}

impl Drop for IssuedBuffer {
    fn drop(&mut self) {
        let mut provider = self.provider.take();
        let held = *self.references.get_mut();
        // The references this value holds are still counted here; any other is a receiver's. The
        // record keeps the provider and names the buffer; it holds no reference of it.
        if self.buffer.ref_count() as usize > held {
            if let Some(provider) = provider.take() {
                keep(Orphan {
                    info: self.buffer.info.clone(),
                    _provider: provider,
                });
            }
        }
        if held == 0 {
            // SAFETY: the buffer is taken here, once, and not used after: `self` is being
            // dropped. Its reference is a receiver's, handed on by a put this value was given up
            // to, and that receiver gives it back.
            unsafe { ManuallyDrop::take(&mut self.buffer).hand_over_reference() };
        } else {
            for _ in 1..held {
                give_back(&self.buffer);
            }
            // SAFETY: the buffer is dropped here, once, and not used after: `self` is being
            // dropped. Its drop gives back the last reference this value holds.
            unsafe { ManuallyDrop::drop(&mut self.buffer) };
        }
        drop(provider);
        sweep_orphans();
    }
}

/// The layout of `size` bytes at an alignment of `2^alignment_pow` bytes, or `InvalidInput` when
/// there is none: no bytes, an alignment too large to name, or a size that is not a multiple of
/// it.
fn layout_of(size: usize, alignment_pow: u8) -> io::Result<MemoryLayout> {
    AllocAlignment::new(alignment_pow)
        .and_then(|alignment| MemoryLayout::new(size, alignment))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))
}

/// A provider over the default POSIX backend: one segment of `size` bytes whose every chunk is
/// aligned to `2^alignment_pow` bytes, carved by upstream's default allocator
/// (`commons/zenoh-shm/src/api/provider/shm_provider.rs` @
/// `pub fn default_backend<Layout>(layout: Layout)`).
pub fn posix_pool(
    size: usize,
    alignment_pow: u8,
) -> io::Result<Arc<ShmProvider<PosixShmProviderBackend>>> {
    let provider = ShmProviderBuilder::default_backend(layout_of(size, alignment_pow)?)
        .wait()
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(Arc::new(provider))
}

/// A provider kept for a buffer whose owner has let go while some receiver still held it.
struct Orphan {
    info: ShmBufInfo,
    _provider: Arc<dyn Any + Send + Sync>,
}

impl Orphan {
    /// Whether no receiver can need the provider any more: every one has let go, the slot holds
    /// another buffer, the watchdog gave up on the holders, or the header cannot be read.
    fn is_finished(&self) -> bool {
        match zenoh_shm::header_state(&self.info.metadata) {
            Ok(state) => {
                state.generation != self.info.generation || state.refcount == 0 || state.invalidated
            }
            Err(_) => true,
        }
    }
}

/// The providers the process keeps, and the hold on the reactor they take while there are any.
struct Kept {
    orphans: Vec<Orphan>,
    reactor: Option<ReactorHold>,
}

fn orphans() -> &'static Mutex<Kept> {
    static ORPHANS: Mutex<Kept> = Mutex::new(Kept {
        orphans: Vec::new(),
        reactor: None,
    });
    &ORPHANS
}

/// How many providers are kept, written under the lock of [`orphans`] and read without it: a
/// buffer of this process that drops sweeps, and nearly always has nothing to sweep.
static KEPT: AtomicUsize = AtomicUsize::new(0);

/// Keep `orphan`'s provider until no receiver needs it.
fn keep(orphan: Orphan) {
    let mut kept = orphans().lock();
    kept.orphans.push(orphan);
    KEPT.store(kept.orphans.len(), Ordering::Release);
    if kept.reactor.is_none() {
        kept.reactor = Some(hold_reactor());
    }
    wake_reactor();
}

/// Let go of every kept provider no receiver needs any more. Run when a buffer of this process is
/// issued or dropped, owned or received, and on the reactor's clock for a receiver in another
/// process.
pub(crate) fn sweep_orphans() {
    if KEPT.load(Ordering::Acquire) == 0 {
        return;
    }
    // One sweep at a time, the drop of what it took out included: a sweep that returns has let
    // go of every provider that was finished when it began, whoever else swept beside it, and
    // `KEPT` counts a provider until it is dropped, so a sweep that reads 0 has nothing pending.
    static SWEEP: Mutex<()> = Mutex::new(());
    let released = {
        let _sweep = SWEEP.lock();
        // A provider that drops reclaims its slots, which takes the storage's locks, so each
        // finished one is taken out under the list's lock and dropped after it: one at a time,
        // which takes no memory for a list of them.
        loop {
            let finished = {
                let mut kept = orphans().lock();
                let at = kept.orphans.iter().position(Orphan::is_finished);
                at.map(|at| kept.orphans.swap_remove(at))
            };
            if finished.is_none() {
                break;
            }
        }
        let mut kept = orphans().lock();
        KEPT.store(kept.orphans.len(), Ordering::Release);
        if kept.orphans.is_empty() {
            kept.reactor.take()
        } else {
            None
        }
    };
    // Let go of the reactor with neither lock of the sweep held: the last hold waits for the
    // reactor's thread to end, and that thread's tick sweeps.
    drop(released);
}

/// How many providers the process keeps for buffers a receiver still holds. A diagnostic: the
/// witness that a provider is kept while it is needed and let go of after.
pub fn orphans_held() -> usize {
    KEPT.load(Ordering::Acquire)
}

/// How often the reactor runs: upstream's validator period, the interval its handoff reactor
/// sleeps (`commons/zenoh-shm/src/watchdog/validator.rs` @
/// `WatchdogValidator::new(Duration::from_millis(100));`).
pub const REACTOR_INTERVAL: Duration = Duration::from_millis(100);

/// The reactor of the transport's shared-memory bookkeeping. The watchdog of the segments is
/// `zenoh-shm`'s confirmator and validator (`docs/shm-transport.md`, section 6); what runs here is
/// the transport's own, which upstream runs on its handoff reactor.
pub(crate) static REACTOR: Reactor = Reactor::new(reactor_tick);

/// Hold the reactor of the process: what needs its clock, a transmit handoff or the kept
/// providers, holds it for as long as it does.
pub(crate) fn hold_reactor() -> ReactorHold {
    REACTOR.hold()
}

/// Tell the reactor there is something its clock lets go of: a provider kept, or the first chunk
/// of a band sent and not yet acknowledged. It takes the reactor's own lock alone, which the
/// reactor holds in no tick.
pub(crate) fn wake_reactor() {
    REACTOR.wake();
}

/// A thread that runs `tick` every [`REACTOR_INTERVAL`] from a wake until a tick answers that
/// nothing is left for it, sleeps with no clock until the next wake, and is ended and joined when
/// the last hold goes. The clock is what a holder in another process needs: it lowers a count in
/// shared memory and wakes nobody here. Upstream's reactor is a task of its runtime, which returns
/// once its static is dropped at the process's exit
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @
/// `static mut GLOBAL_HANDOFF_REACTOR: HandoffReactor = HandoffReactor::new();`); a thread of
/// this one left running when its sessions have closed is one a C program's leak check counts.
pub(crate) struct Reactor {
    /// One pass, which answers whether anything is left for the next.
    tick: fn() -> bool,
    state: Mutex<ReactorState>,
    /// Told when the thread is to end or has something to tick for, which ends its wait.
    told: Condvar,
}

struct ReactorState {
    holds: usize,
    thread: Option<StdThread>,
    /// Counts the threads told to end. A thread ticks only while this is the value it was started
    /// with, so one told to end never ticks beside the one a later hold starts.
    generation: u64,
    /// Whether a tick is due an interval from now.
    due: bool,
}

std::thread_local! {
    /// The reactor whose thread this is, if any. Read rather than `std::thread::current`, which
    /// on a thread the library did not start (a C program's main thread) makes a handle that
    /// lives until the process exits, and that a leak check counts.
    static ON_REACTOR: Cell<*const Reactor> = const { Cell::new(core::ptr::null()) };
}

/// One hold of a [`Reactor`]: its thread runs while any hold is alive.
#[must_use = "the reactor ends when its last hold drops"]
pub(crate) struct ReactorHold {
    reactor: &'static Reactor,
}

impl Reactor {
    const fn new(tick: fn() -> bool) -> Self {
        Self {
            tick,
            state: Mutex::new(ReactorState {
                holds: 0,
                thread: None,
                generation: 0,
                due: false,
            }),
            told: Condvar::new(),
        }
    }

    /// Hold the reactor, starting its thread when none runs. A thread that cannot be spawned
    /// leaves the bookkeeping to the buffers' own events, and the next hold tries again: a
    /// provider is then let go of when a buffer of this process next comes or goes, and a handoff
    /// keeps what it sent until its link lets go of it.
    fn hold(&'static self) -> ReactorHold {
        let mut state = self.state.lock();
        state.holds += 1;
        if state.thread.is_none() {
            let generation = state.generation;
            static REACTOR: ThreadRole = ThreadRole::new("zext-shm");
            state.thread = REACTOR.spawn(move || self.run(generation)).ok();
        }
        ReactorHold { reactor: self }
    }

    fn run(&self, generation: u64) {
        ON_REACTOR.with(|on| on.set(core::ptr::from_ref(self)));
        // The thread's own word, so one told to end beside its tick marks nothing due for the
        // thread a later hold starts.
        let mut left = false;
        loop {
            let mut state = self.state.lock();
            while state.generation == generation && !state.due && !left {
                state = self.told.wait(state);
            }
            let (mut state, _) = self
                .told
                .wait_timeout_while(state, REACTOR_INTERVAL, |state| {
                    state.generation == generation
                });
            if state.generation != generation {
                return;
            }
            // Before the tick: a wake that comes beside it is for what the tick may have passed.
            state.due = false;
            drop(state);
            left = (self.tick)();
        }
    }

    /// Have the thread tick an interval from now, if no tick is due already.
    fn wake(&self) {
        let mut state = self.state.lock();
        if !state.due {
            state.due = true;
            self.told.notify_all();
        }
    }

    /// Let go of one hold; the last one tells the thread to end, wakes it and waits for it, with
    /// no lock of the reactor held, so the wait is at most the tick it is in.
    fn release(&self) {
        let ended = {
            let mut state = self.state.lock();
            state.holds = state.holds.saturating_sub(1);
            if state.holds > 0 {
                return;
            }
            state.generation = state.generation.wrapping_add(1);
            state.due = false;
            state.thread.take()
        };
        let Some(thread) = ended else {
            return;
        };
        // The reactor's own tick can let go of the last hold, when a poll or a sweep drops what
        // held it: the thread then ends as that tick returns, and cannot wait for itself.
        if ON_REACTOR.with(Cell::get) == core::ptr::from_ref(self) {
            return;
        }
        self.told.notify_all();
        // A thread that panicked has said so on stderr; its end is all that is waited for.
        let _ = thread.join();
    }

    /// Whether the reactor's thread runs.
    #[cfg(all(test, any(feature = "model", all(unix, feature = "session-extshm"))))]
    pub(crate) fn running(&self) -> bool {
        self.state.lock().thread.is_some()
    }
}

impl Drop for ReactorHold {
    fn drop(&mut self) {
        self.reactor.release();
    }
}

/// One pass of the reactor: the kept providers, and with the handshake the poll of the handoff
/// counters, which lets a sender release a chunk its receiver has acknowledged. The thread calls
/// this every [`REACTOR_INTERVAL`] while it answers that something is left; a test calls it to
/// make a window pass.
pub(crate) fn reactor_tick() -> bool {
    sweep_orphans();
    let kept = orphans_held() > 0;
    #[cfg(feature = "session-extshm")]
    let kept = crate::shm_auth_segment::poll_tx_handoffs() || kept;
    kept
}

/// A copy of `bytes` in a buffer of `provider`, as the transport's and not the application's: a
/// link that negotiated shared memory is sent its descriptor and any other its bytes, and a
/// receiver of the sending session itself is handed the bytes, as upstream's, which copies at the
/// link, hands them. `None` when the provider has no room for it after the collection and the
/// defragmentation upstream's copy allows itself (`io/zenoh-transport/src/common/shm/interop.rs` @
/// `.with_unsafe_policy::<Defragment<GarbageCollect<JustAlloc, JustAlloc, ConstBool<false>>>>()`),
/// and for no bytes; the message is then sent as it is. The C ABI's session and the top crate's
/// copy through this one function.
pub fn transport_copy<B>(provider: &Arc<ShmProvider<B>>, bytes: &[u8]) -> Option<ShmSendHandle>
where
    B: ShmProviderBackend + Send + Sync + 'static,
{
    // SAFETY: the policy is upstream's for this copy: it may collect a chunk the watchdog
    // invalidated, which no holder in this process reads, and the buffer it returns is this
    // function's alone until it is sent.
    let allocated = unsafe {
        provider
            .alloc(bytes.len())
            .with_unsafe_policy::<Defragment<GarbageCollect<JustAlloc, JustAlloc, ConstBool<false>>>>()
            .wait()
    };
    let mut buffer = allocated.ok()?.into_inner();
    AsMut::<[u8]>::as_mut(&mut buffer).copy_from_slice(bytes);
    let issued = IssuedBuffer::new(buffer, Arc::clone(provider) as Arc<dyn Any + Send + Sync>);
    Some(ShmBuffer::new(Arc::new(issued), ReceiverView::Bytes).into_handle())
}

/// What a descriptor's chunk is doing, as its own metadata slot says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceState {
    /// The slot still holds the buffer the descriptor names, with this many references
    /// outstanding (the owner's, and one per descriptor sent and not yet given back). Zero means
    /// every holder has let go and the provider has not yet collected it.
    Held(u32),
    /// The slot's generation has moved on: the provider collected this chunk, so every holder had
    /// let go and any descriptor naming it is stale.
    Reclaimed,
}

/// The header the descriptor names, or `None` when its metadata segment cannot be opened.
fn header_of(descriptor: &ShmDescriptor) -> Option<HeaderState> {
    zenoh_shm::header_state(&MetadataDescriptor {
        id: descriptor.metadata_id,
        index: descriptor.metadata_index,
    })
    .ok()
}

/// Read a descriptor's chunk state from its metadata segment, or `None` when that segment cannot
/// be opened. A diagnostic, and the instrument the cross-implementation witnesses read the OTHER
/// side's bookkeeping with: whether a zenoh publisher's chunk was released by a wz receiver is a
/// fact in a segment zenoh owns.
pub fn reference_state(descriptor: &ShmDescriptor) -> Option<ReferenceState> {
    let state = header_of(descriptor)?;
    Some(if state.generation != descriptor.generation {
        ReferenceState::Reclaimed
    } else {
        ReferenceState::Held(state.refcount)
    })
}

/// Where a descriptor's chunk lies, as its own header names it: the data segment's id and the
/// chunk's offset in that segment, or `None` when the metadata segment cannot be opened or the
/// slot holds another generation. A diagnostic, like [`reference_state`].
pub fn chunk_position(descriptor: &ShmDescriptor) -> Option<(u32, u32)> {
    let state = header_of(descriptor)?;
    (state.generation == descriptor.generation).then_some((state.segment, state.chunk))
}

/// Whether a descriptor's chunk has been invalidated by its provider's watchdog: `Some(true)` once
/// no holder confirmed it for a whole validation window, `None` when the metadata segment cannot
/// be opened or the slot holds another generation. A diagnostic, like [`reference_state`].
pub fn is_invalidated(descriptor: &ShmDescriptor) -> Option<bool> {
    let state = header_of(descriptor)?;
    (state.generation == descriptor.generation).then_some(state.invalidated)
}

/// A chunk an advanced publisher puts is a buffer a provider of the process issued: its bytes for a
/// peer that did not negotiate shared memory, and its handle for one that did.
#[cfg(feature = "advanced-publisher")]
impl wz_ext_pubsub::advanced_publisher::ShmChunk for IssuedBuffer {
    fn bytes(&self) -> &[u8] {
        IssuedBuffer::bytes(self)
    }

    fn send_handle(self: Arc<Self>) -> ShmSendHandle {
        IssuedBuffer::send_handle(&self)
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::shm_reader::ShmReaderResolver;
    use wz_session_core::extshm::ShmResolver;

    fn issued(bytes: &[u8]) -> IssuedBuffer {
        let mut buffer = IssuedBuffer::alloc(bytes.len()).expect("a buffer of its own pool");
        buffer.write(bytes);
        buffer
    }

    /// A reservation dropped before its frame left gives its reference back; a committed one
    /// leaves it with the receiver.
    ///
    /// Turned red by a reservation that does not count in the buffer's own header, or that gives
    /// back a committed reference.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_reservation_gives_its_reference_back_unless_committed() {
        let buffer = issued(b"reserved");
        let descriptor = buffer.descriptor();
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(1)));

        let wire = buffer.wire_reference();
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(2)));
        drop(wire);
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(1)));

        let handle = Arc::new(buffer).send_handle();
        let reservation = handle.reserve_for_receiver();
        assert_eq!(reservation.descriptor(), descriptor);
        reservation.commit();
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(2)),
            "the committed reference is the receiver's"
        );
    }

    /// Read the buffer `descriptor` names as a receiver of the session's links is handed it, and
    /// let go of it: the reference its frame carried goes back, and with it the provider the
    /// process kept for that receiver, if it was the last.
    fn receive(descriptor: &ShmDescriptor) {
        let held = ShmReaderResolver::of_default_set()
            .resolve_shared(descriptor)
            .expect("the descriptor resolves");
        drop(held);
    }

    /// A buffer its owner gave up to a put that planned two receivers takes the second reference
    /// before either frame, and hands its owner's to the last: once the first receiver lets go the
    /// chunk is still the buffer's, held by the second alone, and once both have let go the
    /// provider has it back. Upstream's sender takes each frame's reference before its message
    /// lets go of the owner's (`commons/zenoh-codec/src/core/zbuf.rs` @
    /// `unsafe { shmb.inc_ref_count() };`). Turned red by a plan that takes none ahead (the first
    /// receiver's release leaves the header at none, and the slot reads reclaimed), or by a put
    /// that keeps the owner's reference past its frames (the last receiver is not alone).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_given_up_buffer_is_held_by_its_last_receiver_alone_after_an_earlier_one_let_go() {
        let buffer = issued(b"given up");
        let descriptor = buffer.descriptor();
        let handle = IssuedBuffer::into_send_handle(Arc::new(buffer));
        handle.plan_receivers(2);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(2)),
            "both references taken before any frame"
        );
        let first = handle.reserve_for_receiver();
        first.commit();
        let second = handle.reserve_for_receiver();
        second.commit();
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(2)),
            "the frames took the planned references, no more"
        );
        assert!(handle.planned_out());
        receive(&descriptor);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the chunk is still the buffer's for the second receiver"
        );
        drop(handle);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the owner's reference went with the last frame"
        );
        receive(&descriptor);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Reclaimed),
            "the provider was kept for the last receiver and went with it"
        );
    }

    /// A reference a planned put drew for a frame that was not sent goes back to the plan, and the
    /// next frame is handed it: the header never counts more than the plan took. The CONTROL is
    /// the plan of one, which takes nothing beyond the owner's. Turned red by a reservation of a
    /// planned put that gives its reference back to the header (the owner's would then be given
    /// back while the buffer is still to be sent, and the header read none).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_reference_a_planned_put_did_not_send_goes_back_to_the_plan() {
        let buffer = issued(b"not sent");
        let descriptor = buffer.descriptor();
        let handle = IssuedBuffer::into_send_handle(Arc::new(buffer));
        handle.plan_receivers(1);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "CONTROL: a plan of one takes nothing beyond the owner's"
        );
        drop(handle.reserve_for_receiver());
        assert!(!handle.planned_out(), "the reference is the plan's again");
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(1)));
        handle.reserve_for_receiver().commit();
        assert!(handle.planned_out());
        drop(handle);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the receiver holds the owner's reference"
        );
        receive(&descriptor);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Reclaimed)
        );
    }

    /// The view the session's own subscribers are handed of a planned buffer is one of the plan's
    /// references, so once the handle is dropped the view holds the buffer alone. Turned red by a
    /// view that takes a reference beside the one the plan held for it (the header then counts
    /// two while the view lives).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn the_view_of_a_planned_buffer_is_handed_the_plans_reference() {
        let buffer = issued(b"own view");
        let descriptor = buffer.descriptor();
        let handle = IssuedBuffer::into_send_handle(Arc::new(buffer));
        handle.plan_receivers(1);
        let view = handle.receiver_view().expect("a view");
        assert!(handle.planned_out());
        drop(handle);
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(1)));
        assert!(view.shm_chunk().expect("a chunk").is_unique());
        drop(view);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Reclaimed)
        );
    }

    /// A put plans nothing of a buffer its owner still holds, nor of one no plan was made for:
    /// each receiver's reference is taken as its frame is, and the owner's stays with the owner.
    /// Turned red by a plan that takes the reference of an owner who did not give the buffer up
    /// (the owner's drop would then give back a receiver's).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_buffer_its_owner_kept_or_no_put_planned_takes_each_reference_as_it_goes() {
        let kept = Arc::new(issued(b"kept"));
        let descriptor = kept.descriptor();
        let handle = kept.send_handle();
        handle.plan_receivers(2);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "nothing planned of a buffer its owner holds"
        );
        handle.reserve_for_receiver().commit();
        assert!(!handle.planned_out());
        drop(handle);
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(2)));
        drop(kept);
        receive(&descriptor);

        let unplanned = issued(b"unplanned");
        let descriptor = unplanned.descriptor();
        let handle = IssuedBuffer::into_send_handle(Arc::new(unplanned));
        handle.reserve_for_receiver().commit();
        assert_eq!(reference_state(&descriptor), Some(ReferenceState::Held(2)));
        drop(handle);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the owner's reference went back with the handle"
        );
        receive(&descriptor);
    }

    /// The reader of the process reads a buffer this process issued, and the reference the sender
    /// took for it is given back when the read buffer drops.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn the_reader_of_the_process_reads_a_buffer_this_process_issued() {
        let buffer = issued(b"one reader");
        let wire = buffer.wire_reference();
        let descriptor = wire.descriptor();
        wire.commit();
        let read = ShmReaderResolver::of_default_set()
            .resolve(&descriptor)
            .expect("the descriptor resolves");
        assert_eq!(read, b"one reader");
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the receiver gave its reference back"
        );
        assert_eq!(
            buffer.protocol(),
            0,
            "the default backend is the POSIX protocol"
        );
    }

    /// A held view is a holder of its own: the owner is not the only holder while it lives, and
    /// the view is once the owner has let go, whose provider the process keeps until then.
    ///
    /// Turned red by a view that shares the owner's reference, or by a provider dropped with its
    /// owner while a view still held its buffer (the slot would read reclaimed).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_held_view_is_a_holder_of_its_own_and_keeps_the_provider() {
        let buffer = issued(b"held");
        let descriptor = buffer.descriptor();
        assert!(buffer.is_unique());
        let view = buffer.receiver_view().expect("a view");
        assert!(!buffer.is_unique(), "the view holds a reference");
        let chunk = view.shm_chunk().expect("a chunk of shared memory");
        assert!(!chunk.is_unique(), "and so does the owner");

        drop(buffer);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the provider is kept for the view"
        );
        assert!(view.shm_chunk().expect("a chunk").is_unique());
        assert_eq!(view.as_slice(), b"held");

        drop(view);
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Reclaimed),
            "the provider goes the moment the last holder in this process lets go"
        );
    }

    /// A buffer whose owner let go while a remote receiver held it keeps its provider until the
    /// receiver gives its reference back.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_provider_outlives_its_owner_while_a_receiver_holds_its_buffer() {
        let buffer = issued(b"in flight");
        let wire = buffer.wire_reference();
        let descriptor = wire.descriptor();
        wire.commit();
        drop(buffer);
        sweep_orphans();
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Held(1)),
            "the descriptor in flight is not made stale"
        );
        assert!(orphans_held() >= 1, "the provider is kept for the receiver");
        assert!(
            orphans().lock().reactor.is_some(),
            "a kept provider holds the reactor whose clock lets go of it"
        );
        // Read as another process reads it, and let go of as another process lets go: nothing
        // of this process's comes or goes, so the reactor's clock is what notices.
        let read = ShmReaderResolver::of_default_set()
            .read(&descriptor)
            .expect("the receiver reads what was sent");
        assert_eq!(AsRef::<[u8]>::as_ref(&*read), b"in flight");
        drop(read);
        reactor_tick();
        assert_eq!(
            reference_state(&descriptor),
            Some(ReferenceState::Reclaimed)
        );
        // Other tests of the process keep providers of their own, so what is read is that the
        // reactor is held exactly while some provider is kept.
        let kept = orphans().lock();
        assert_eq!(
            kept.reactor.is_some(),
            !kept.orphans.is_empty(),
            "the kept providers hold the reactor while there are any, and only then"
        );
    }

    /// What a receiver of the sending session is handed, by the kind of view.
    ///
    /// Turned red by a shared view that takes a reference of its own, or by a bytes view that hands
    /// a chunk.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn the_view_a_session_is_handed_follows_its_kind() {
        let owner = Arc::new(issued(b"view"));
        let holder: Arc<dyn ShmBufHolder> = owner.clone();

        let shared = ShmBuffer::new(Arc::clone(&holder), ReceiverView::Shared);
        let view = shared.receiver_view().expect("the holder itself");
        assert_eq!(owner.buffer().ref_count(), 1, "no reference of its own");
        let (any, range) = view.host_storage().expect("a storage of its own kind");
        let storage = any.downcast_ref::<SharedView>().expect("the shared view");
        assert!(Arc::ptr_eq(storage.holder(), &holder));
        assert_eq!(range, 0..4);
        assert!(view.shm_writable_ptr().is_none(), "the sender holds it too");

        let held = ShmBuffer::new(Arc::clone(&holder), ReceiverView::Held);
        let view = held.receiver_view().expect("a holder of its own");
        assert_eq!(owner.buffer().ref_count(), 2);
        drop(view);

        let bytes = ShmBuffer::new(holder, ReceiverView::Bytes);
        assert!(
            bytes.receiver_view().is_none(),
            "the session is handed the bytes"
        );
        assert_eq!(bytes.bytes(), b"view");
    }

    /// The bytes a receiver of the sending session is handed let go of the holder they share, once, where
    /// they are the storage's only bytes, and so do a received buffer's; bytes another holds as well keep
    /// it. Turned red by a let-go that asks nothing of the storage, knows one kind of view alone, or lets
    /// go of it a second time as the bytes drop.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a buffer of its own pool is a POSIX segment, which the interpreter cannot make"
    )]
    fn a_views_sole_bytes_let_go_of_what_they_hold() {
        let owner = Arc::new(issued(b"view"));
        let holder: Arc<dyn ShmBufHolder> = owner.clone();
        let shared = ShmBuffer::new(Arc::clone(&holder), ReceiverView::Shared);
        let view = shared.receiver_view().expect("the holder itself");
        drop(shared);
        assert_eq!(Arc::strong_count(&owner), 3, "CONTROL: the view holds it");
        let other = view.clone();
        // SAFETY: nothing is let go of, as another holds the storage.
        unsafe { let_go(&view) };
        assert_eq!(Arc::strong_count(&owner), 3, "another holds the bytes");
        drop(other);
        for _ in 0..2 {
            // SAFETY: neither `view` nor its storage is read below.
            unsafe { let_go(&view) };
        }
        assert_eq!(Arc::strong_count(&owner), 2);
        drop(view);
        assert_eq!(Arc::strong_count(&owner), 2, "let go of once");

        let held = ShmBuffer::new(holder, ReceiverView::Held);
        let view = held.receiver_view().expect("a holder of its own");
        assert_eq!(owner.buffer().ref_count(), 2, "CONTROL: one of its own");
        // SAFETY: neither `view` nor its storage is read below.
        unsafe { let_go(&view) };
        assert_eq!(owner.buffer().ref_count(), 1);
    }

    /// The transport's copy holds the bytes and offers a receiver of the session no view; no bytes
    /// are no copy.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a provider's segment is a POSIX one, which the interpreter cannot make"
    )]
    fn a_transport_copy_holds_the_bytes_and_offers_the_session_no_view() {
        let provider = Arc::new(
            ShmProviderBuilder::default_backend(1usize << 16)
                .wait()
                .expect("a provider"),
        );
        let bytes = [7u8; 4096];
        let copy = transport_copy(&provider, &bytes).expect("room for the copy");
        assert_eq!(copy.bytes(), &bytes[..]);
        assert!(copy.receiver_view().is_none());
        assert!(
            transport_copy(&provider, &[]).is_none(),
            "no bytes, no copy"
        );
        assert!(
            transport_copy(&provider, &[1u8; 1 << 20]).is_none(),
            "a copy the pool cannot hold is sent as it is"
        );
    }

    /// A pool does not map a chunk it did not issue: freeing it later would corrupt the allocator.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a provider's segment is a POSIX one, which the interpreter cannot make"
    )]
    fn a_pool_does_not_map_a_chunk_it_did_not_issue() {
        use std::num::NonZeroUsize;
        use zenoh_shm::api::common::types::PtrInSegment;
        use zenoh_shm::api::provider::chunk::{AllocatedChunk, ChunkDescriptor};

        let provider = ShmProviderBuilder::default_backend(1usize << 16)
            .wait()
            .expect("a provider");
        let mut foreign = vec![0u8; 64];
        let chunk = AllocatedChunk::new(
            ChunkDescriptor::new(1, 0, NonZeroUsize::new(64).expect("non-zero")),
            PtrInSegment::new(foreign.as_mut_ptr(), Arc::new(())),
        );
        assert!(provider.map(chunk, 64).is_err());
    }
}

/// The reactor's thread beside its holds, under every schedule of them.
#[cfg(all(test, feature = "model"))]
mod reactor_searches {
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wz_host_sync::{model, monotonic_ns, sleep_ms, Mutex};

    use super::{Reactor, ReactorHold, REACTOR_INTERVAL};

    const INTERVAL_MS: u64 = REACTOR_INTERVAL.as_millis() as u64;

    /// The thread ticks once an interval while a hold is alive, is joined when the last one goes,
    /// and a later hold starts it again. Turned red by a release that leaves the thread running or
    /// does not wake it, or a hold that starts none.
    #[test]
    fn the_reactor_runs_while_held_and_ends_with_its_last_hold() {
        static TICKS: AtomicUsize = AtomicUsize::new(0);
        fn tick() -> bool {
            TICKS.fetch_add(1, Ordering::SeqCst);
            true
        }
        static REACTOR: Reactor = Reactor::new(tick);

        model::check(|| {
            TICKS.store(0, Ordering::SeqCst);
            assert!(!REACTOR.running(), "no hold, no thread");
            let first = REACTOR.hold();
            let second = REACTOR.hold();
            assert!(REACTOR.running());
            REACTOR.wake();
            sleep_ms(INTERVAL_MS + 1);
            assert_eq!(TICKS.load(Ordering::SeqCst), 1, "one interval, one tick");
            drop(first);
            assert!(REACTOR.running(), "one hold is left");
            let released_at = monotonic_ns();
            drop(second);
            assert!(!REACTOR.running(), "the last hold ends the thread");
            assert_eq!(
                monotonic_ns(),
                released_at,
                "with no wait for its next tick"
            );
            sleep_ms(3 * INTERVAL_MS);
            assert_eq!(
                TICKS.load(Ordering::SeqCst),
                1,
                "a reactor whose last hold went ticks no more"
            );

            let again = REACTOR.hold();
            assert!(REACTOR.running(), "a later hold starts it again");
            REACTOR.wake();
            sleep_ms(INTERVAL_MS + 1);
            assert_eq!(TICKS.load(Ordering::SeqCst), 2);
            drop(again);
            assert!(!REACTOR.running());
        });
    }

    /// A thread with nothing to tick for sleeps, however long it is held; a wake has it tick an
    /// interval later, once more for each tick that answers something is left, and then it sleeps
    /// again. Turned red by a thread that ticks on its clock alone, or one that stops with
    /// something left.
    #[test]
    fn a_reactor_ticks_from_a_wake_until_nothing_is_left() {
        static TICKS: AtomicUsize = AtomicUsize::new(0);
        static LEFT: AtomicUsize = AtomicUsize::new(0);
        fn tick() -> bool {
            TICKS.fetch_add(1, Ordering::SeqCst);
            let left = LEFT.load(Ordering::SeqCst).saturating_sub(1);
            LEFT.store(left, Ordering::SeqCst);
            left > 0
        }
        static REACTOR: Reactor = Reactor::new(tick);

        model::check(|| {
            TICKS.store(0, Ordering::SeqCst);
            let hold = REACTOR.hold();
            sleep_ms(3 * INTERVAL_MS);
            assert_eq!(TICKS.load(Ordering::SeqCst), 0, "held, with nothing to do");
            LEFT.store(2, Ordering::SeqCst);
            REACTOR.wake();
            sleep_ms(INTERVAL_MS + 1);
            assert_eq!(TICKS.load(Ordering::SeqCst), 1);
            sleep_ms(3 * INTERVAL_MS);
            assert_eq!(TICKS.load(Ordering::SeqCst), 2, "the second left nothing");
            LEFT.store(1, Ordering::SeqCst);
            REACTOR.wake();
            sleep_ms(3 * INTERVAL_MS);
            assert_eq!(TICKS.load(Ordering::SeqCst), 3);
            drop(hold);
        });
    }

    /// The last hold let go of as a tick falls due either ends the thread before the tick or
    /// waits for it: none comes after the release returned. Turned red by a release that does
    /// not wait for the thread, or by a thread that ticks without reading whether it was told to
    /// end.
    #[test]
    fn a_release_as_a_tick_falls_due_leaves_no_tick_after_it() {
        static TICKS: AtomicUsize = AtomicUsize::new(0);
        fn tick() -> bool {
            // Where the holder may run between the thread's reading that it is not ended and what
            // its tick does.
            model::switch_point();
            TICKS.fetch_add(1, Ordering::SeqCst);
            true
        }
        static REACTOR: Reactor = Reactor::new(tick);

        let seen = std::sync::Arc::new(Mutex::new(BTreeSet::new()));
        let counts = std::sync::Arc::clone(&seen);
        model::check(move || {
            TICKS.store(0, Ordering::SeqCst);
            let hold = REACTOR.hold();
            REACTOR.wake();
            sleep_ms(INTERVAL_MS);
            drop(hold);
            let at_release = TICKS.load(Ordering::SeqCst);
            counts.lock().insert(at_release);
            sleep_ms(3 * INTERVAL_MS);
            assert_eq!(TICKS.load(Ordering::SeqCst), at_release);
        });
        assert_eq!(
            *seen.lock(),
            BTreeSet::from([0, 1]),
            "CONTROL: the tick came first in some schedules and the release in others"
        );
    }

    /// The reactor's own tick can let go of the last hold: its thread then ends as the tick
    /// returns, rather than waiting for itself. Turned red by a release that joins the thread it
    /// runs on, which never ends.
    #[test]
    fn a_tick_that_lets_go_of_the_last_hold_ends_its_own_thread() {
        static HELD: Mutex<Option<ReactorHold>> = Mutex::new(None);
        static LET_GO: AtomicUsize = AtomicUsize::new(0);
        fn tick() -> bool {
            let hold = HELD.lock().take();
            if let Some(hold) = hold {
                drop(hold);
                LET_GO.fetch_add(1, Ordering::SeqCst);
            }
            false
        }
        static REACTOR: Reactor = Reactor::new(tick);

        model::check(|| {
            LET_GO.store(0, Ordering::SeqCst);
            let hold = REACTOR.hold();
            *HELD.lock() = Some(hold);
            REACTOR.wake();
            sleep_ms(INTERVAL_MS + 1);
            assert_eq!(
                LET_GO.load(Ordering::SeqCst),
                1,
                "the tick that let go of the last hold returned"
            );
            assert!(!REACTOR.running(), "the last hold ended the reactor");
        });
    }

    /// A hold taken as the last one goes finds the reactor's thread or starts one, and neither
    /// thread waits for the other. Turned red by a release that ends the thread a later hold
    /// counts on, or that keeps the reactor's lock while it waits.
    #[test]
    fn a_hold_taken_as_the_last_one_goes_has_a_thread() {
        fn tick() -> bool {
            false
        }
        static REACTOR: Reactor = Reactor::new(tick);

        model::check(|| {
            let last = REACTOR.hold();
            model::scope(|scope| {
                scope.spawn(|| {
                    let hold = REACTOR.hold();
                    assert!(REACTOR.running(), "a held reactor has a thread");
                    drop(hold);
                });
                drop(last);
            });
            assert!(!REACTOR.running());
        });
    }
}
