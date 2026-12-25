//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/net/runtime/mod.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). The provider of the
// session is made here, from the `transport/shared_memory` section, where upstream asks the
// transport manager for it through the runtime's `get_shm_provider`
// (docs/zenoh-api-on-the-engine.md, slice Z7a).

//! What a session does with the `transport/shared_memory` section of its configuration.
//!
//! * [`init_if_asked`]: initialise the shared memory subsystem as the session opens
//!   (`mode` = `init`), which upstream does whether or not the session has a provider;
//! * with `unstable`, the provider of the session, made when it is first asked for. Upstream
//!   builds one in the transport manager (`ShmContext::new`, `LazyShmProvider`): the section says
//!   whether the session has one at all (`enabled`, and `transport_optimization/enabled`) and how
//!   big its pool is (`transport_optimization/pool_size`). It is made on a thread of its own the
//!   first time it is asked for, and the asker is given the receiver of the result, which a later
//!   ask turns into the provider (or into an error that stays).
//!
//! The provider is `zenoh-shm`'s, the crate the engine and the C ABI allocate from as well: one
//! shared-memory system in the process (`docs/shm-transport.md`, section 6). A buffer of it crosses
//! the engine as the buffer it is (`transport` below), and the implicit promotion of a large put,
//! query value or reply into it is the engine's one copy, which this crate asks for before the
//! engine sends (`transport::Promoter`).

/// Initialise the shared memory subsystem as the session opens when the configuration asks for it
/// (`transport/shared_memory/mode` = `init`); in the default `lazy` mode the first use does.
pub(crate) fn init_if_asked(config: &zenoh_config::ExpandedConfig) {
    if matches!(
        config.transport().shared_memory().mode(),
        zenoh_config::ShmInitMode::Init
    ) {
        zenoh_shm::init::init();
    }
}

/// What carries a buffer of shared memory across the engine, in both directions.
///
/// The engine owns the one implementation of a buffer it sends and of the reader it hands one up
/// with (`wz_shm_host::shm_buffer` and `shm_reader`, `docs/shm-transport.md` section 6): a
/// buffer is `zenoh-shm`'s `ShmBufInner` whoever holds it. What this crate adds is the holder:
/// the slice of the application's `ZBytes` a put is made of, which the engine sends as it is, and
/// which a receiver of the sending session is handed as itself. A buffer the reader of the process
/// hands up is the `ShmBufInner` this crate's application receives as a `ZShm`. The reference a
/// sender takes for its receiver is the one the receiver's buffer gives back when it drops,
/// exactly as in upstream's codec.
#[cfg(all(feature = "shared-memory", wz_engine))]
pub(crate) mod transport {
    use std::{any::Any, sync::Arc};

    use wz_session_core::{extshm::ShmSendHandle, link::RxBytes};
    use wz_shm_host::{
        shm_buffer::{ReceiverView, SharedView, ShmBufHolder, ShmBuffer},
        shm_reader::ReceivedBuffer,
    };
    use zenoh_buffers::ZSlice;
    use zenoh_shm::ShmBufInner;

    use crate::api::bytes::ZBytes;

    fn buffer_of(slice: &ZSlice) -> Option<&ShmBufInner> {
        slice.downcast_ref::<ShmBufInner>()
    }

    /// A slice of shared memory the application gave, as the engine holds it: the buffer is the
    /// slice's, and the slice itself is what a receiver of the session is handed back.
    struct SliceHolder {
        slice: ZSlice,
    }

    impl ShmBufHolder for SliceHolder {
        fn buffer(&self) -> &ShmBufInner {
            // Checked where the holder is made: the slice is a `ShmBufInner`.
            buffer_of(&self.slice).expect("a holder wraps a shared-memory slice")
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    /// The payload a received view carries, when it is a whole buffer of shared memory: one the
    /// reader of the process read, or the application's own buffer handed to a receiver of the
    /// session that sent it. `None` for any other bytes, which the caller copies as it always did.
    pub(crate) fn payload_of(view: &RxBytes) -> Option<ZBytes> {
        let (any, range) = view.host_storage()?;
        // A payload that is a part of the buffer is not the buffer.
        if let Some(received) = any.downcast_ref::<ReceivedBuffer>() {
            let buffer = received.buffer();
            return (range == (0..AsRef::<[u8]>::as_ref(&**buffer).len()))
                .then(|| ZBytes::from_shm_slice(ZSlice::from(Arc::clone(buffer))));
        }
        let shared = any.downcast_ref::<SharedView>()?;
        let holder = shared.holder().as_any().downcast_ref::<SliceHolder>()?;
        (range == (0..holder.slice.as_slice().len()))
            .then(|| ZBytes::from_shm_slice(holder.slice.clone()))
    }

    /// The buffer a put of `payload` is sent from, when it is one slice of shared memory: the
    /// application's, which a receiver of the session is handed as itself.
    pub(crate) fn send_handle_of(payload: &ZBytes) -> Option<ShmSendHandle> {
        let slice = payload.single_shm_slice()?;
        buffer_of(slice)?;
        let holder: Arc<dyn ShmBufHolder> = Arc::new(SliceHolder {
            slice: slice.clone(),
        });
        Some(ShmBuffer::new(holder, ReceiverView::Shared).into_handle())
    }

    /// The implicit optimisation of large messages: a payload that is a plain buffer as large as
    /// `transport/shared_memory/transport_optimization/message_size_threshold` is copied into the
    /// session's provider, so that it is sent to a peer that negotiated shared memory as a
    /// descriptor and not as bytes (upstream does the same at the link, per peer, in
    /// `io/zenoh-transport/src/common/shm/interop.rs` @ `fn wrap_in_place<const ID: u8>(`).
    ///
    /// Done for a message the configuration lists (`messages`: a put, the value of a query, a
    /// reply) and only when some peer could read it, so a session none of whose peers shares
    /// memory copies nothing. The provider is made on the first large message, in the background,
    /// and a message that finds it not yet made is sent as bytes, as upstream's is.
    ///
    /// The copy is the transport's and not the application's, the engine's one copy
    /// (`wz_shm_host::shm_buffer::transport_copy`, which the C ABI's session copies through
    /// too): the engine sends its descriptor to a face that negotiated shared memory and its bytes
    /// to any other, and a receiver of the session itself is handed the bytes, as upstream's,
    /// which copies at the link, hands them.
    #[cfg(feature = "unstable")]
    pub(crate) struct Promoter {
        provider: Arc<super::LazyShmProvider>,
        /// Which payloads are copied: the engine's one reading of the configuration, by which the
        /// C ABI's session decides as well.
        promotion: wz_open_plan::session_defaults::ShmPromotion,
    }

    #[cfg(feature = "unstable")]
    impl Promoter {
        /// The promoter of a session whose open compiled `promotion`, or `None` when the session
        /// has no provider to copy into (shared memory off, or its transport optimisation off).
        pub(crate) fn new(
            promotion: wz_open_plan::session_defaults::ShmPromotion,
            provider: Option<&Arc<super::LazyShmProvider>>,
        ) -> Option<Self> {
            Some(Self {
                provider: Arc::clone(provider?),
                promotion,
            })
        }

        /// `payload` as a buffer of shared memory, when a `message` of it is to be promoted and
        /// some peer could read the promoted buffer; `None` when it is to be sent as it is. A
        /// delete carries no payload, and upstream's policy has no category for it.
        pub(crate) fn promote(
            &self,
            message: zenoh_config::DataMessage,
            payload: &ZBytes,
            peer_shares_memory: impl FnOnce() -> bool,
        ) -> Option<ShmSendHandle> {
            use wz_open_plan::session_defaults::PromotedMessage;

            let message = match message {
                zenoh_config::DataMessage::Put => PromotedMessage::Put,
                zenoh_config::DataMessage::Query => PromotedMessage::Query,
                zenoh_config::DataMessage::Reply => PromotedMessage::Reply,
                zenoh_config::DataMessage::Delete => return None,
            };
            if !self.promotion.admits(message, payload.len()) {
                return None;
            }
            if payload.single_shm_slice().is_some() || !peer_shares_memory() {
                return None;
            }
            let crate::net::runtime::ShmProviderState::Ready(provider) = self.provider.state()
            else {
                return None;
            };
            wz_shm_host::shm_buffer::transport_copy(&provider, &payload.to_bytes())
        }
    }

    /// The reader every session of the tokio engine is given: the reader of the process, over the
    /// storage of clients the application opened the session with, or over the process's global
    /// one. The cooperative engine makes its one reader over the same storage itself
    /// (`wz_capi_coop::SessionShm`).
    #[cfg(feature = "engine-tokio")]
    pub(crate) fn resolver_factory(
        storage: Option<Arc<zenoh_shm::api::client_storage::ShmClientStorage>>,
    ) -> Arc<dyn Fn() -> Box<dyn wz_session_core::extshm::ShmResolver + Send + Sync> + Send + Sync>
    {
        use wz_shm_host::shm_reader::{global_client_storage, ShmReaderResolver};

        Arc::new(move || {
            let storage = storage.clone().unwrap_or_else(global_client_storage);
            Box::new(ShmReaderResolver::new(storage))
        })
    }

    /// The reference a sender takes for its receiver, counted in the buffer's own header: given
    /// back when the frame is not sent, and kept for the receiver when it is.
    #[cfg(test)]
    mod reservation_tests {
        use wz_shm_host::shm_reader::ShmReaderResolver;
        use zenoh_core::Wait;
        use zenoh_shm::api::provider::shm_provider::{
            ConstBool, Defragment, GarbageCollect, JustAlloc, ShmProviderBuilder,
        };

        use super::*;

        /// A payload that is one buffer of a provider of its own, and the provider, which must
        /// outlive it.
        fn a_shared_payload() -> (impl Sized, ZBytes) {
            let provider = ShmProviderBuilder::default_backend(65536usize)
                .wait()
                .expect("a provider");
            // SAFETY: the policy is upstream's for a copy into a fresh buffer; the buffer is ours
            // alone until it is put in the payload.
            let mut buffer = unsafe {
                provider
                    .alloc(64)
                    .with_unsafe_policy::<Defragment<GarbageCollect<JustAlloc, JustAlloc, ConstBool<false>>>>()
                    .wait()
            }
            .expect("a buffer");
            buffer.as_mut().copy_from_slice(&[7u8; 64]);
            let payload = ZBytes::from_shm_slice(buffer.into());
            (provider, payload)
        }

        fn references(payload: &ZBytes) -> u32 {
            let slice = payload
                .single_shm_slice()
                .expect("one slice of shared memory");
            buffer_of(slice)
                .expect("a buffer of shared memory")
                .ref_count()
        }

        #[test]
        fn a_reservation_that_is_dropped_gives_its_reference_back() {
            let (_provider, payload) = a_shared_payload();
            let base = references(&payload);
            let handle = send_handle_of(&payload).expect("a handle of the buffer");

            let reservation = handle.reserve_for_receiver();
            assert_eq!(
                references(&payload),
                base + 1,
                "the receiver's reference is taken"
            );
            drop(reservation);
            assert_eq!(
                references(&payload),
                base,
                "the frame was not sent: it is given back"
            );
        }

        /// ONE READER IN THE PROCESS: a buffer the application allocated is read by the reader the
        /// engine gives every session it opens, a buffer the engine allocated (as the C ABI does)
        /// by the reader this crate gives its sessions, and each is handed up as the buffer itself,
        /// which this crate reads back as a `ZShm`; the reference each sender took comes back when
        /// the receiver lets go.
        ///
        /// Turned red by a second implementation of the reader: a resolver of this crate's own
        /// hands up a storage `payload_of` does not read back from the engine's, or the engine's
        /// hands up one this crate cannot read back as a buffer.
        #[cfg(feature = "engine-tokio")]
        #[test]
        fn one_reader_reads_the_buffers_of_both_providers() {
            // This crate's provider, as a peer of this crate sends its buffer.
            let (_provider, payload) = a_shared_payload();
            let base = references(&payload);
            let reservation = send_handle_of(&payload)
                .expect("a handle of the buffer")
                .reserve_for_receiver();
            let ours = reservation.descriptor();
            reservation.commit();
            // A buffer the engine allocated, as the C ABI sends its buffer.
            let mut engine = wz_shm_host::shm_buffer::IssuedBuffer::alloc(64)
                .expect("a buffer the engine allocated");
            engine.write(&[9u8; 64]);
            let wire = engine.wire_reference();
            let theirs = wire.descriptor();
            wire.commit();

            use wz_session_core::extshm::ShmResolver;

            let engines_reader = ShmReaderResolver::global();
            let make_ours = resolver_factory(None);
            let our_reader = make_ours();
            let read_by_the_engine = engines_reader
                .resolve_shared(&ours)
                .expect("the engine's reader reads this crate's buffer");
            let read_by_us = our_reader
                .resolve_shared(&theirs)
                .expect("this crate's reader reads the engine's buffer");
            for (view, byte) in [(&read_by_the_engine, 7u8), (&read_by_us, 9u8)] {
                assert!(view.as_slice().iter().all(|&b| b == byte));
                let read_back = payload_of(view).expect("the view is the buffer itself");
                assert!(
                    read_back.single_shm_slice().is_some(),
                    "the application is handed the buffer, not a copy of it"
                );
            }
            assert_eq!(
                references(&payload),
                base + 1,
                "the receiver holds the reference its sender took"
            );
            drop(read_by_the_engine);
            assert_eq!(
                references(&payload),
                base,
                "the receiver's drop returns the reference"
            );
            drop(read_by_us);
            drop(engine);
        }

        /// A receiver of the session that sent the application's buffer is handed that buffer
        /// itself, through the engine's one send buffer: the same slice, and no reference of its
        /// own.
        ///
        /// Turned red by a view that copies the buffer, or that is a holder of its own.
        #[test]
        fn a_receiver_of_the_session_is_handed_the_applications_buffer_itself() {
            let (_provider, payload) = a_shared_payload();
            let base = references(&payload);
            let handle = send_handle_of(&payload).expect("a handle of the buffer");
            let view = handle
                .receiver_view()
                .expect("the session is handed the buffer");
            assert_eq!(references(&payload), base, "no reference of its own");
            let read_back = payload_of(&view).expect("the view is the application's buffer");
            let ours = payload.single_shm_slice().expect("one slice");
            let theirs = read_back.single_shm_slice().expect("one slice");
            assert_eq!(
                ours.as_slice().as_ptr(),
                theirs.as_slice().as_ptr(),
                "the same buffer, not a copy"
            );
            assert_eq!(references(&payload), base);
        }

        #[test]
        fn a_committed_reservation_leaves_the_receivers_reference_and_the_receiver_returns_it() {
            let (_provider, payload) = a_shared_payload();
            let base = references(&payload);
            let handle = send_handle_of(&payload).expect("a handle of the buffer");

            let reservation = handle.reserve_for_receiver();
            let descriptor = reservation.descriptor();
            reservation.commit();
            assert_eq!(
                references(&payload),
                base + 1,
                "the frame left: exactly one reference stands for the receiver"
            );

            let resolver = ShmReaderResolver::global();
            let received = resolver
                .read(&descriptor)
                .expect("the receiver reads the descriptor");
            assert_eq!(
                references(&payload),
                base + 1,
                "reading takes no reference of its own"
            );
            drop(received);
            assert_eq!(
                references(&payload),
                base,
                "the receiver's drop returns the reference"
            );
        }
    }

    /// What the implicit optimisation copies: a message the list names, from the threshold up,
    /// when some peer could read the copy; and the copy is the transport's, whose bytes a receiver
    /// of the session itself is handed, where a buffer the application gave is handed as itself.
    #[cfg(all(test, feature = "unstable"))]
    mod promoter_tests {
        use std::cell::Cell;

        use zenoh_config::DataMessage;
        use zenoh_core::Wait;
        use zenoh_shm::api::provider::shm_provider::ShmProviderBuilder;

        use super::*;

        /// A promoter of the configuration whose `transport_optimization` section is
        /// `optimisation`, its provider made, deciding by what the engine's open compiles from
        /// the same document.
        fn promoter(optimisation: &str) -> Promoter {
            let document = format!(
                r#"{{ transport: {{ shared_memory: {{
                      transport_optimization: {{ {optimisation} }} }} }} }}"#
            );
            let config = crate::config::Config::from_json5(&document)
                .expect("a configuration zenoh reads")
                .0
                .expanded();
            let node = wz_open_plan::zenoh_config::ZenohNodeConfig::from_json5(&document)
                .expect("a document the engine reads")
                .config;
            let promotion = wz_open_plan::open_plan::session_defaults_of(&node)
                .expect("defaults the engine compiles")
                .shm_promotion;
            let provider = super::super::provider_of(&config).expect("a provider");
            let made = provider.made_here();
            assert!(
                matches!(made, crate::net::runtime::ShmProviderState::Ready(_)),
                "{made:?}"
            );
            Promoter::new(promotion, Some(&provider)).expect("a promoter")
        }

        /// The default threshold, 3072 bytes, and one byte past it.
        fn large() -> ZBytes {
            ZBytes::from(vec![7u8; 3073])
        }

        #[test]
        fn by_default_a_large_put_value_and_reply_are_copied_for_a_peer_that_reads_them() {
            let promoter = promoter("");
            for message in [DataMessage::Put, DataMessage::Query, DataMessage::Reply] {
                let handle = promoter
                    .promote(message, &large(), || true)
                    .unwrap_or_else(|| panic!("{message:?} is copied"));
                assert_eq!(handle.bytes(), large().to_bytes().as_ref());
                assert!(
                    handle.receiver_view().is_none(),
                    "the copy of a {message:?} is the transport's: the session itself is \
                     handed its bytes"
                );
            }
            assert!(
                promoter
                    .promote(DataMessage::Delete, &large(), || true)
                    .is_none(),
                "a delete has no payload to copy"
            );
        }

        #[test]
        fn a_message_the_list_leaves_out_is_not_copied_and_no_peer_is_asked_about() {
            let promoter = promoter(r#"messages: ["put"]"#);
            let asked = Cell::new(0);
            let peer = || {
                asked.set(asked.get() + 1);
                true
            };
            assert!(promoter.promote(DataMessage::Put, &large(), peer).is_some());
            for message in [DataMessage::Query, DataMessage::Reply] {
                assert!(
                    promoter.promote(message, &large(), peer).is_none(),
                    "{message:?}"
                );
            }
            assert_eq!(asked.get(), 1, "only the listed put asked about a peer");
        }

        #[test]
        fn a_small_payload_or_one_no_peer_could_read_is_not_copied() {
            let promoter = promoter("");
            let small = ZBytes::from(vec![7u8; 3071]);
            assert!(promoter
                .promote(DataMessage::Put, &small, || true)
                .is_none());
            assert!(promoter
                .promote(DataMessage::Put, &large(), || false)
                .is_none());
        }

        #[test]
        fn a_buffer_the_application_gave_is_not_copied_and_is_handed_as_itself() {
            let promoter = promoter("");
            let provider = ShmProviderBuilder::default_backend(1usize << 16)
                .wait()
                .expect("a provider");
            let mut buffer = provider.alloc(4096usize).wait().expect("a buffer");
            buffer.as_mut().copy_from_slice(&[9u8; 4096]);
            let payload = ZBytes::from_shm_slice(buffer.into());
            assert!(
                promoter
                    .promote(DataMessage::Put, &payload, || true)
                    .is_none(),
                "a buffer goes as itself"
            );
            let handle = send_handle_of(&payload).expect("a handle of the buffer");
            assert!(
                handle.receiver_view().is_some(),
                "the session itself is handed the application's buffer"
            );
        }
    }
}

#[cfg(feature = "unstable")]
pub(crate) use lazy::{provider_of, LazyShmProvider};

#[cfg(feature = "unstable")]
mod lazy {
    use std::{
        num::NonZeroUsize,
        sync::{Arc, Mutex, MutexGuard},
    };

    use zenoh_core::Wait;
    use zenoh_shm::api::{
        protocol_implementations::posix::posix_shm_provider_backend::PosixShmProviderBackend,
        provider::shm_provider::{ShmProvider, ShmProviderBuilder},
    };

    use crate::net::runtime::ShmProviderState;

    type Provider = ShmProvider<PosixShmProviderBackend>;
    type Made = Option<Arc<Provider>>;

    /// Where the session of a provider was opened. The buffers of a session of a simulated world are
    /// left to that world, and the watchdog, which counts on the host's clock, gives up on none.
    #[derive(Clone, Copy)]
    struct Home {
        #[cfg(all(
            any(test, feature = "test-support"),
            feature = "app-transport",
            feature = "program-driver",
            feature = "time-base",
            not(feature = "engine-tokio")
        ))]
        in_a_world: bool,
    }

    impl Home {
        /// The home of the session this thread is opening.
        fn of_the_open() -> Self {
            Self {
                #[cfg(all(
                    any(test, feature = "test-support"),
                    feature = "app-transport",
                    feature = "program-driver",
                    feature = "time-base",
                    not(feature = "engine-tokio")
                ))]
                in_a_world: crate::api::sim_world::is_opening(),
            }
        }

        /// `provider` as a session of this home has it.
        fn settle(self, provider: Provider) -> Provider {
            #[cfg(all(
                any(test, feature = "test-support"),
                feature = "app-transport",
                feature = "program-driver",
                feature = "time-base",
                not(feature = "engine-tokio")
            ))]
            if self.in_a_world {
                return provider.unwatched();
            }
            provider
        }
    }

    enum Stage {
        /// Not asked for yet: the size of the pool to make.
        Enabled(NonZeroUsize),
        /// Being made.
        Initializing(flume::Receiver<Made>),
        Ready(Arc<Provider>),
        /// Could not be made; it stays so.
        Error,
    }

    fn held(stage: &Mutex<Stage>) -> MutexGuard<'_, Stage> {
        stage
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The making of a session's provider, which the first ask for it starts. It leaves what it made
    /// in the stage, where the next ask finds it whoever waited, and tells each who waits.
    struct Making {
        size: usize,
        home: Home,
        stage: Arc<Mutex<Stage>>,
        told: flume::Sender<Made>,
    }

    impl Making {
        fn run(self) {
            let made = match ShmProviderBuilder::default_backend(self.size).wait() {
                Ok(provider) => Some(Arc::new(self.home.settle(provider))),
                Err(error) => {
                    tracing::error!("Error creating lazy ShmProvider: {error}");
                    None
                }
            };
            let mut stage = held(&self.stage);
            *stage = match &made {
                Some(provider) => Stage::Ready(provider.clone()),
                None => Stage::Error,
            };
            // The stage lends no receiver from here on, so each there is has a word of its own.
            for _ in 0..self.told.receiver_count() {
                let _ = self.told.send(made.clone());
            }
        }

        /// Run it on a thread of its own.
        fn beside(self) -> std::io::Result<()> {
            static PROVIDER: wz_host_sync::ThreadRole =
                wz_host_sync::ThreadRole::new("zext-shmpool");
            PROVIDER.builder().spawn(move || self.run()).map(drop)
        }
    }

    impl Drop for Making {
        /// A making that ended with nothing made, as one no thread ran, is an error that stays.
        fn drop(&mut self) {
            let mut stage = held(&self.stage);
            if matches!(*stage, Stage::Initializing(_)) {
                *stage = Stage::Error;
            }
        }
    }

    /// The provider of a session, lazily made.
    pub(crate) struct LazyShmProvider {
        stage: Arc<Mutex<Stage>>,
        home: Home,
    }

    impl std::fmt::Debug for LazyShmProvider {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("LazyShmProvider").finish_non_exhaustive()
        }
    }

    impl LazyShmProvider {
        pub(crate) fn new(pool_size: NonZeroUsize) -> Self {
            Self {
                stage: Arc::new(Mutex::new(Stage::Enabled(pool_size))),
                home: Home::of_the_open(),
            }
        }

        /// The provider as it is now: the first ask starts it, and a later one finds it made.
        pub(crate) fn state(&self) -> ShmProviderState {
            self.state_started_by(Making::beside)
        }

        /// The provider made before this returns, on the caller's thread, or why it could not be.
        #[cfg(test)]
        pub(crate) fn made_here(&self) -> ShmProviderState {
            self.state_started_by(|making| {
                making.run();
                Ok(())
            });
            self.state()
        }

        /// [`Self::state`], whose first ask starts the provider's making by `start`.
        fn state_started_by(
            &self,
            start: impl FnOnce(Making) -> std::io::Result<()>,
        ) -> ShmProviderState {
            let mut stage = held(&self.stage);
            let size = match &*stage {
                Stage::Enabled(size) => size.get(),
                Stage::Initializing(receiver) => {
                    return ShmProviderState::Initializing(receiver.clone())
                }
                Stage::Ready(provider) => return ShmProviderState::Ready(provider.clone()),
                Stage::Error => return ShmProviderState::Error,
            };
            let (told, receiver) = flume::unbounded();
            *stage = Stage::Initializing(receiver.clone());
            // The making takes the stage, so it is let go of before one is started.
            drop(stage);
            let making = Making {
                size,
                home: self.home,
                stage: Arc::clone(&self.stage),
                told,
            };
            if let Err(error) = start(making) {
                // Let go of unstarted, the making left the error in the stage.
                tracing::error!("Error creating lazy ShmProvider: {error}");
                return ShmProviderState::Error;
            }
            ShmProviderState::Initializing(receiver)
        }
    }

    /// The provider a session would make, from the shared memory section of its configuration.
    ///
    /// `None` is a session with no provider: shared memory disabled, or its transport
    /// optimisation.
    pub(crate) fn provider_of(
        config: &zenoh_config::ExpandedConfig,
    ) -> Option<Arc<LazyShmProvider>> {
        let shm = config.transport().shared_memory();
        if !*shm.enabled() {
            return None;
        }
        let optimisation = &shm.transport_optimization;
        (*optimisation.enabled()).then(|| Arc::new(LazyShmProvider::new(*optimisation.pool_size())))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn expanded(shared_memory: &str) -> zenoh_config::ExpandedConfig {
            crate::config::Config::from_json5(&format!(
                r#"{{ transport: {{ shared_memory: {{ {shared_memory} }} }} }}"#
            ))
            .expect("a configuration zenoh reads")
            .0
            .expanded()
        }

        #[test]
        fn the_configuration_decides_whether_a_session_has_a_provider() {
            assert!(provider_of(&expanded("")).is_some(), "the default has one");
            assert!(
                provider_of(&expanded("enabled: false")).is_none(),
                "shared memory off"
            );
            assert!(
                provider_of(&expanded("transport_optimization: { enabled: false }")).is_none(),
                "the transport optimisation off"
            );
            assert!(
                provider_of(&expanded(
                    "enabled: false, transport_optimization: { enabled: true }"
                ))
                .is_none(),
                "the optimisation is no reason to have one when shared memory is off"
            );
        }

        fn of_pool(size: usize) -> LazyShmProvider {
            LazyShmProvider::new(NonZeroUsize::new(size).expect("a pool of a size"))
        }

        /// The first ask starts the one making of the provider, held here by hand: every ask until
        /// it is done finds the provider being made, and every ask after it finds it there. Turned
        /// red by an ask that starts a second making, or by one that does not take what was made.
        #[test]
        fn the_first_ask_starts_the_provider_and_it_is_there_once_it_is_made() {
            let provider = of_pool(1 << 20);
            let mut started = Vec::new();
            for _ in 0..2 {
                let state = provider.state_started_by(|making| {
                    started.push(making);
                    Ok(())
                });
                assert!(
                    matches!(state, ShmProviderState::Initializing(_)),
                    "{state:?}"
                );
                assert!(state.into_option().is_none(), "into_option never waits");
            }
            let [making] = <[Making; 1]>::try_from(started)
                .unwrap_or_else(|started| panic!("{} makings are started", started.len()));
            making.run();
            for _ in 0..2 {
                let state = provider.state();
                assert!(matches!(state, ShmProviderState::Ready(_)), "{state:?}");
            }
        }

        /// Each who waits is given the one provider, and the next ask finds it there though their waits
        /// took what the making told. Turned red by a making that tells one waiter, or one whose
        /// outcome the next ask learns from what a waiter may have taken.
        #[test]
        fn each_who_waits_is_given_the_provider_and_the_next_ask_finds_it() {
            let provider = of_pool(1 << 20);
            let mut started = None;
            let waiters = [(), ()].map(|()| {
                provider.state_started_by(|making| {
                    started = Some(making);
                    Ok(())
                })
            });
            started.expect("the first ask starts the making").run();
            let [first, second] =
                waiters.map(|state| state.wait().expect("a waiter is given the provider"));
            assert!(Arc::ptr_eq(&first, &second), "one provider");
            let found = provider.state();
            assert!(
                matches!(&found, ShmProviderState::Ready(held) if Arc::ptr_eq(held, &first)),
                "{found:?}"
            );
        }

        /// A making that ends with no provider, as one whose thread panicked, lets its waiter go with
        /// none and is an error to the next ask.
        #[test]
        fn a_making_let_go_is_an_error_to_its_waiter_and_to_the_next_ask() {
            let provider = of_pool(1 << 20);
            let mut started = None;
            let waiter = provider.state_started_by(|making| {
                started = Some(making);
                Ok(())
            });
            drop(started.expect("the first ask starts the making"));
            assert!(waiter.wait().is_none());
            let found = provider.state();
            assert!(matches!(found, ShmProviderState::Error), "{found:?}");
        }

        /// A session opened outside a world has its buffers watched by the process's watchdog, in a
        /// build that has the world too. Turned red by a provider left unwatched by the build alone.
        #[test]
        fn the_watchdog_watches_the_provider_of_a_session_outside_a_world() {
            let made = of_pool(1 << 20).made_here().into_option();
            assert!(made.expect("it is made").is_watched());
        }

        /// The thread an ask starts makes the provider with nothing else asked of it. Turned red by
        /// a making no thread runs, whose waiter is let go with no provider.
        #[test]
        fn waiting_for_the_first_ask_gives_the_provider() {
            assert!(of_pool(1 << 20).state().wait().is_some());
        }

        #[test]
        fn a_pool_no_system_gives_and_a_making_not_started_are_errors_that_stay() {
            let never = |_| panic!("it does not try again");
            let provider = of_pool(1 << 62);
            let failed = provider.made_here();
            assert!(matches!(failed, ShmProviderState::Error), "{failed:?}");
            assert!(matches!(
                provider.state_started_by(never),
                ShmProviderState::Error
            ));

            let provider = of_pool(1 << 20);
            let refused = provider
                .state_started_by(|_| Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)));
            assert!(matches!(refused, ShmProviderState::Error), "{refused:?}");
            assert!(matches!(
                provider.state_started_by(never),
                ShmProviderState::Error
            ));
        }
    }
}
