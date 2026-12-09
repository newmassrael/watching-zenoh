// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A storage hosted on a session: the capture of what is put under its key, the answer to what is
//! asked of it, and the data both share, over a seam ([`StorageHost`]) any session implements.
//!
//! Upstream's storage service declares a subscriber on the storage's key and a complete queryable
//! on the same key, and routes each sample to the newer-wins gate and each query to the stored set
//! (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/service.rs` @
//! `let storage_sub = match self.session.declare_subscriber(storage_key_expr).await {`). Those two
//! declarations, the clock an unstamped sample is stamped with and the reading of a declaration the
//! transport could not carry are all this asks of the session it is hosted on; the gate and the
//! answer are [`StorageState`]'s. So the service is written once here and every host (the tokio
//! engine's session, a session of the Rust API) implements the seam.
//!
//! A storage is two things with different lifetimes. The DATA is the [`StorageState`] over its
//! backend, the storage's for as long as it is hosted. The two declarations are a BINDING to one
//! session, as live as that session: a host that serves one session after another rebinds the
//! storage to each ([`StorageService::rebind`]), and a storage whose first declaration the
//! transport could not carry is hosted UNBOUND rather than lost ([`StorageService::is_bound`]).

use alloc::sync::Arc;

// The lock is re-exported so a driver builds or names the shared state without naming the
// platform; which lock it is (the host's or a critical section) is the build's choice.
pub use wz_platform::sync::Lock;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::TimestampHint;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;

use crate::storage_backend::{MemoryStorage, StorageBackend, StorageReadError};
use crate::storage_config::StorageConfig;
use crate::storage_state::StorageState;

/// The data of a storage, shared by its capture, its answer and the drivers that read or sweep it
/// (the digest publisher, the garbage collector, the aligner): one gate, never a copy.
pub type SharedState<B> = Arc<Lock<StorageState<B>>>;

/// What a storage asks of the session it is hosted on.
pub trait StorageHost {
    /// The capture's declaration: dropping it undeclares the capture.
    type Capture;
    /// The answer's declaration: dropping it undeclares the answer.
    type Answer;
    /// Why the session refused the capture's declaration.
    type CaptureError;
    /// Why the session refused the answer's declaration.
    type AnswerError;

    /// Declare on `keyexpr` a subscriber that hands every sample it receives to `on_sample`.
    fn declare_capture<F>(
        &self,
        keyexpr: &str,
        on_sample: F,
    ) -> Result<Self::Capture, Self::CaptureError>
    where
        F: FnMut(&SampleRef<'_>) + Send + 'static;

    /// Declare on `keyexpr` a queryable, complete as `complete` says, that hands every query it
    /// receives and the replies' sink to `on_query`.
    fn declare_answer<F>(
        &self,
        keyexpr: &str,
        complete: bool,
        on_query: F,
    ) -> Result<Self::Answer, Self::AnswerError>
    where
        F: FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static;

    /// The stamp a sample that carries no timestamp is versioned with, made for a storage whose
    /// identity is `local_zid`: the session's clock, as upstream stamps it
    /// (`sample.timestamp().cloned().unwrap_or(self.session.new_timestamp())`), so it competes
    /// with a publisher's stamp by time.
    fn fallback_stamp(
        &self,
        local_zid: &SessionZid,
    ) -> impl FnMut() -> TimestampHint + Send + 'static;

    /// Whether the capture was refused because nothing reached the wire, which a later binding
    /// repairs, rather than for a fact about the storage that every session would refuse again.
    fn capture_unreachable(error: &Self::CaptureError) -> bool;

    /// [`Self::capture_unreachable`], for the answer.
    fn answer_unreachable(error: &Self::AnswerError) -> bool;
}

/// Why a storage could not be hosted: the session refused one of its declarations, or the backend
/// could not list what it holds.
#[derive(Debug)]
pub enum StorageServiceError<S, Q> {
    /// The capture subscriber's declaration was refused.
    Subscribe(S),
    /// The answering queryable's declaration was refused.
    Queryable(Q),
    /// The backend could not list what it holds when the storage opened, so the newer-wins record
    /// could not be hydrated and nothing is hosted, as upstream refuses the storage
    /// (`plugins/zenoh-plugin-storage-manager/src/storages_mgt/mod.rs` @ `failed with: {e:?}`).
    BackendUnreadable(StorageReadError),
}

/// The error of a storage hosted on `H`.
pub type HostedError<H> =
    StorageServiceError<<H as StorageHost>::CaptureError, <H as StorageHost>::AnswerError>;

/// A storage hosted on a session: its data and, while bound, the session's two declarations,
/// `C` the capture's and `A` the answer's ([`StorageHost::Capture`], [`StorageHost::Answer`]).
/// Dropping it undeclares both.
///
/// The type names the declarations rather than the host, so that a holder of a storage (a
/// manager's table, an engine's) names it with no bound of the host's.
pub struct StorageService<C, A, B: StorageBackend = MemoryStorage> {
    state: SharedState<B>,
    // `None` is hosted and not bound: the binding's declarations are dropped and made again by
    // `rebind`, the data is not.
    binding: Option<(C, A)>,
}

impl<C, A, B> StorageService<C, A, B>
where
    B: StorageBackend + Send + 'static,
{
    /// Host on `host` the storage `config` describes, over `backend`: `key_expr` is what it captures
    /// and answers, `complete` what its queryable declares, and `strip_prefix` the mount its keys
    /// are held relative to (with `storage-mgr-strip-prefix`). The name, the volume and the garbage
    /// collection are the manager's. `local_zid` stamps a sample that carries no timestamp.
    ///
    /// A declaration the transport could not carry leaves the storage hosted and unbound; any other
    /// refusal is a fact about the storage and refuses it.
    pub fn declare_with_backend<H>(
        host: &H,
        config: &StorageConfig,
        local_zid: SessionZid,
        backend: B,
    ) -> Result<Self, HostedError<H>>
    where
        H: StorageHost<Capture = C, Answer = A>,
    {
        #[cfg(feature = "storage-mgr-strip-prefix")]
        let state = StorageState::with_strip_prefix(backend, config.strip_prefix.clone());
        #[cfg(not(feature = "storage-mgr-strip-prefix"))]
        let state = StorageState::new(backend);
        let state: SharedState<B> = Arc::new(Lock::new(
            state.map_err(StorageServiceError::BackendUnreadable)?,
        ));
        let binding = match bind(host, config, &state, &local_zid) {
            Ok(binding) => Some(binding),
            Err(e) if unreachable::<H>(&e) => None,
            Err(e) => return Err(e),
        };
        Ok(Self { state, binding })
    }

    /// Declare this storage's capture and answer again on `host`, keeping its data. `config` is the
    /// one it was declared from. A refused rebinding leaves the storage on the binding it had.
    pub fn rebind<H>(
        &mut self,
        host: &H,
        config: &StorageConfig,
        local_zid: SessionZid,
    ) -> Result<(), HostedError<H>>
    where
        H: StorageHost<Capture = C, Answer = A>,
    {
        let binding = bind(host, config, &self.state, &local_zid)?;
        self.binding = Some(binding);
        Ok(())
    }
}

impl<C, A> StorageService<C, A, MemoryStorage> {
    /// [`Self::declare_with_backend`] over a fresh in-memory `History::Latest` backend.
    pub fn declare<H>(
        host: &H,
        config: &StorageConfig,
        local_zid: SessionZid,
    ) -> Result<Self, HostedError<H>>
    where
        H: StorageHost<Capture = C, Answer = A>,
    {
        Self::declare_with_backend(host, config, local_zid, MemoryStorage::new())
    }
}

impl<C, A, B: StorageBackend> StorageService<C, A, B> {
    /// Whether the storage holds its declarations, so that a host can tell a storage that answers
    /// nothing from one that is not bound.
    pub fn is_bound(&self) -> bool {
        self.binding.is_some()
    }

    /// Run `f` on the stored state under its lock.
    pub fn with_state<O>(&self, f: impl FnOnce(&StorageState<B>) -> O) -> O {
        self.state.with(|state| f(state))
    }

    /// The stored state, for a driver that acts on the same data the storage captures and answers.
    pub fn shared_state(&self) -> SharedState<B> {
        Arc::clone(&self.state)
    }
}

/// The capture and the answer over `state`: the one place both are made.
fn bind<H, B>(
    host: &H,
    config: &StorageConfig,
    state: &SharedState<B>,
    local_zid: &SessionZid,
) -> Result<(H::Capture, H::Answer), HostedError<H>>
where
    H: StorageHost,
    B: StorageBackend + Send + 'static,
{
    let mut stamp = host.fallback_stamp(local_zid);
    let captured = Arc::clone(state);
    let capture = host
        .declare_capture(&config.key_expr, move |sample: &SampleRef<'_>| {
            captured.with(|state| state.apply_sample(sample, &mut stamp));
        })
        .map_err(StorageServiceError::Subscribe)?;
    let answered = Arc::clone(state);
    let answer = host
        .declare_answer(
            &config.key_expr,
            config.complete,
            move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                answered.with(|state| state.answer_into(query, out));
            },
        )
        .map_err(StorageServiceError::Queryable)?;
    Ok((capture, answer))
}

/// Whether `error` says the declaration did not reach the wire. Only that refusal is tolerated, as
/// the host reads it: a refusal of the key, of the room or of the build would refuse every later
/// binding too.
fn unreachable<H: StorageHost>(error: &HostedError<H>) -> bool {
    match error {
        StorageServiceError::Subscribe(e) => H::capture_unreachable(e),
        StorageServiceError::Queryable(e) => H::answer_unreachable(e),
        StorageServiceError::BackendUnreadable(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;

    use wz_session_core::query_sink::{AnswerParts, ErrParts, ReplyError};
    use wz_session_core::sample::{QosLevel, Sample};

    use crate::storage_backend::{StorageInsertionResult, StorageWriteResult, StoredData};
    use wz_session_core::sample::EncodingHint;

    fn ts(time: u64, zid: u8) -> TimestampHint {
        TimestampHint::new(time, &[zid]).unwrap()
    }

    fn fresh() -> StorageState<MemoryStorage> {
        StorageState::new(MemoryStorage::new()).unwrap()
    }

    fn query(keyexpr: &str) -> QueryRef<'_> {
        QueryRef::new(1, keyexpr, QosLevel::DEFAULT)
    }

    // Each reply's key and payload, and the encoding and time of a stamped one; an answer under
    // the queried key is recorded with an empty key.
    #[derive(Default)]
    struct RecordingReplyOut {
        keyed: Vec<(String, Vec<u8>)>,
        stamped: Vec<(String, Option<u32>, u64, Vec<u8>)>,
    }

    impl ReplyOut for RecordingReplyOut {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            let Some(payload) = parts.body.bytes() else {
                return Ok(());
            };
            let keyexpr = parts.key.unwrap_or_default();
            self.keyed.push((keyexpr.to_string(), payload.to_vec()));
            if let Some(timestamp) = parts.timestamp {
                self.stamped.push((
                    keyexpr.to_string(),
                    parts.encoding.map(|e| e.packed_id),
                    timestamp.time,
                    payload.to_vec(),
                ));
            }
            Ok(())
        }
        fn send_err(&mut self, _parts: ErrParts<'_>) -> Result<(), ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    type OnSample = Box<dyn FnMut(&SampleRef<'_>) + Send>;
    type OnQuery = Box<dyn FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send>;

    /// Why the fake session refuses a declaration.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Refusal {
        /// Nothing reached the wire.
        Unreachable,
        /// The declaration itself is refused.
        Refused,
    }

    /// The declarations a fake session holds, each in the slot its handle empties when dropped.
    #[derive(Default)]
    struct Declared {
        captures: Vec<Option<(String, OnSample)>>,
        answers: Vec<Option<(String, bool, OnQuery)>>,
        stamped_for: Vec<Vec<u8>>,
    }

    /// A session that delivers what the test publishes and asks to what it declared.
    #[derive(Default)]
    struct FakeHost {
        declared: Arc<Lock<Declared>>,
        refuse_capture: Option<Refusal>,
        refuse_answer: Option<Refusal>,
        clock: u64,
    }

    impl FakeHost {
        fn refusing_capture(refusal: Refusal) -> Self {
            Self {
                refuse_capture: Some(refusal),
                ..Self::default()
            }
        }

        fn refusing_answer(refusal: Refusal) -> Self {
            Self {
                refuse_answer: Some(refusal),
                ..Self::default()
            }
        }

        fn publish(&self, sample: &SampleRef<'_>) {
            self.declared.with(|d| {
                for (_, on_sample) in d.captures.iter_mut().flatten() {
                    on_sample(sample);
                }
            });
        }

        fn ask(&self, keyexpr: &str) -> RecordingReplyOut {
            let mut out = RecordingReplyOut::default();
            self.declared.with(|d| {
                for (_, _, on_query) in d.answers.iter_mut().flatten() {
                    on_query(&query(keyexpr), &mut out);
                }
            });
            out
        }

        fn live(&self) -> (usize, usize) {
            self.declared.with(|d| {
                (
                    d.captures.iter().flatten().count(),
                    d.answers.iter().flatten().count(),
                )
            })
        }
    }

    /// The handle of one fake declaration: dropping it empties its slot.
    struct Handle {
        declared: Arc<Lock<Declared>>,
        slot: usize,
        answer: bool,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            self.declared.with(|d| {
                if self.answer {
                    if let Some(slot) = d.answers.get_mut(self.slot) {
                        *slot = None;
                    }
                } else if let Some(slot) = d.captures.get_mut(self.slot) {
                    *slot = None;
                }
            });
        }
    }

    impl StorageHost for FakeHost {
        type Capture = Handle;
        type Answer = Handle;
        type CaptureError = Refusal;
        type AnswerError = Refusal;

        fn declare_capture<F>(&self, keyexpr: &str, on_sample: F) -> Result<Handle, Refusal>
        where
            F: FnMut(&SampleRef<'_>) + Send + 'static,
        {
            if let Some(refusal) = self.refuse_capture {
                return Err(refusal);
            }
            let slot = self.declared.with(|d| {
                d.captures
                    .push(Some((keyexpr.to_string(), Box::new(on_sample))));
                d.captures.len() - 1
            });
            Ok(Handle {
                declared: Arc::clone(&self.declared),
                slot,
                answer: false,
            })
        }

        fn declare_answer<F>(
            &self,
            keyexpr: &str,
            complete: bool,
            on_query: F,
        ) -> Result<Handle, Refusal>
        where
            F: FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
        {
            if let Some(refusal) = self.refuse_answer {
                return Err(refusal);
            }
            let slot = self.declared.with(|d| {
                d.answers
                    .push(Some((keyexpr.to_string(), complete, Box::new(on_query))));
                d.answers.len() - 1
            });
            Ok(Handle {
                declared: Arc::clone(&self.declared),
                slot,
                answer: true,
            })
        }

        fn fallback_stamp(
            &self,
            local_zid: &SessionZid,
        ) -> impl FnMut() -> TimestampHint + Send + 'static {
            let zid = local_zid.to_vec();
            self.declared.with(|d| d.stamped_for.push(zid.clone()));
            let time = self.clock;
            move || TimestampHint::new(time, &zid).unwrap()
        }

        fn capture_unreachable(error: &Refusal) -> bool {
            *error == Refusal::Unreachable
        }

        fn answer_unreachable(error: &Refusal) -> bool {
            *error == Refusal::Unreachable
        }
    }

    /// A backend whose medium cannot be listed.
    struct Unlistable;

    impl StorageBackend for Unlistable {
        fn put(
            &mut self,
            _key: Option<&str>,
            _payload: Vec<u8>,
            _encoding: Option<EncodingHint>,
            _timestamp: TimestampHint,
        ) -> StorageWriteResult {
            Ok(StorageInsertionResult::Inserted)
        }
        fn delete(&mut self, _key: Option<&str>, _timestamp: TimestampHint) -> StorageWriteResult {
            Ok(StorageInsertionResult::Deleted)
        }
        fn get(&self, _key: Option<&str>) -> Result<Vec<StoredData>, StorageReadError> {
            Err(StorageReadError)
        }
        fn get_all_entries(
            &self,
        ) -> Result<Vec<(Option<String>, TimestampHint)>, StorageReadError> {
            Err(StorageReadError)
        }
    }

    fn config(key_expr: &str) -> StorageConfig {
        StorageConfig::new("store", key_expr, "memory")
    }

    #[test]
    fn a_hosted_storage_answers_what_it_captured() {
        let host = FakeHost::default();
        let mut complete = config("demo/**");
        complete.complete = true;
        let storage = StorageService::declare(&host, &complete, [0x01].into()).unwrap();
        assert!(storage.is_bound());
        host.declared.with(|d| {
            let keys: Vec<(&str, bool)> = d
                .answers
                .iter()
                .flatten()
                .map(|(key, complete, _)| (key.as_str(), *complete))
                .collect();
            assert_eq!(
                keys,
                vec![("demo/**", true)],
                "the answer is declared as configured"
            );
            let captures: Vec<&str> = d
                .captures
                .iter()
                .flatten()
                .map(|(k, _)| k.as_str())
                .collect();
            assert_eq!(captures, vec!["demo/**"]);
        });

        host.publish(
            &Sample::new_put("demo/a", vec![1])
                .with_timestamp(ts(10, 1))
                .record(),
        );
        assert_eq!(
            host.ask("demo/*").keyed,
            vec![(String::from("demo/a"), vec![1])],
            "the answer replies what the capture stored"
        );
    }

    #[test]
    fn a_partial_storage_declares_its_answer_partial() {
        let host = FakeHost::default();
        let _storage = StorageService::declare(&host, &config("demo/**"), [0x01].into()).unwrap();
        let complete: Vec<bool> = host
            .declared
            .with(|d| d.answers.iter().flatten().map(|(_, c, _)| *c).collect());
        assert_eq!(complete, vec![false]);
    }

    #[test]
    fn an_unstamped_sample_is_versioned_by_the_hosts_clock() {
        let host = FakeHost {
            clock: 77,
            ..FakeHost::default()
        };
        let storage = StorageService::declare(&host, &config("demo/**"), [0x05].into()).unwrap();
        host.publish(&Sample::new_put("demo/a", vec![9]).record());
        let stored = storage.with_state(|st| st.get_newest(Some("demo/a")).unwrap());
        assert_eq!(stored.map(|d| d.timestamp), Some(ts(77, 5)));
        let stamped_for = host.declared.with(|d| d.stamped_for.clone());
        assert_eq!(
            stamped_for,
            vec![vec![0x05]],
            "the clock is made for the storage's identity"
        );
    }

    #[test]
    fn a_capture_the_transport_could_not_carry_hosts_the_storage_unbound() {
        let gone = FakeHost::refusing_capture(Refusal::Unreachable);
        let mut storage = StorageService::declare(&gone, &config("demo/**"), [0x01].into())
            .expect("an unreachable declaration hosts the storage");
        assert!(!storage.is_bound());
        assert_eq!(gone.live(), (0, 0));

        let next = FakeHost::default();
        storage
            .rebind(&next, &config("demo/**"), [0x01].into())
            .unwrap();
        assert!(storage.is_bound(), "the next session binds it");
        next.publish(
            &Sample::new_put("demo/a", vec![3])
                .with_timestamp(ts(10, 1))
                .record(),
        );
        assert_eq!(
            next.ask("demo/a").keyed,
            vec![(String::from("demo/a"), vec![3])]
        );
    }

    #[test]
    fn an_answer_the_transport_could_not_carry_drops_the_capture_it_made() {
        let gone = FakeHost::refusing_answer(Refusal::Unreachable);
        let storage = StorageService::declare(&gone, &config("demo/**"), [0x01].into())
            .expect("an unreachable declaration hosts the storage");
        assert!(!storage.is_bound());
        assert_eq!(gone.live(), (0, 0), "no capture is left without its answer");
    }

    #[test]
    fn a_refusal_of_the_storage_itself_refuses_it() {
        let refused = FakeHost::refusing_capture(Refusal::Refused);
        assert!(matches!(
            StorageService::declare(&refused, &config("demo/**"), [0x01].into()),
            Err(StorageServiceError::Subscribe(Refusal::Refused))
        ));

        let refused = FakeHost::refusing_answer(Refusal::Refused);
        assert!(matches!(
            StorageService::declare(&refused, &config("demo/**"), [0x01].into()),
            Err(StorageServiceError::Queryable(Refusal::Refused))
        ));
        assert_eq!(refused.live(), (0, 0));
    }

    #[test]
    fn a_refused_rebinding_keeps_the_binding_it_had() {
        let host = FakeHost::default();
        let mut storage =
            StorageService::declare(&host, &config("demo/**"), [0x01].into()).unwrap();
        for refusal in [Refusal::Unreachable, Refusal::Refused] {
            let refusing = FakeHost::refusing_answer(refusal);
            assert!(matches!(
                storage.rebind(&refusing, &config("demo/**"), [0x01].into()),
                Err(StorageServiceError::Queryable(r)) if r == refusal
            ));
            assert!(storage.is_bound());
            assert_eq!(host.live(), (1, 1), "the binding it had is still declared");
        }
    }

    #[test]
    fn a_rebinding_keeps_the_data_and_undeclares_the_old_binding() {
        let first = FakeHost::default();
        let mut storage =
            StorageService::declare(&first, &config("demo/**"), [0x01].into()).unwrap();
        first.publish(
            &Sample::new_put("demo/a", vec![4])
                .with_timestamp(ts(10, 1))
                .record(),
        );

        let second = FakeHost::default();
        storage
            .rebind(&second, &config("demo/**"), [0x01].into())
            .unwrap();
        assert_eq!(
            first.live(),
            (0, 0),
            "the first session's declarations are dropped"
        );
        assert_eq!(second.live(), (1, 1));
        assert_eq!(
            second.ask("demo/a").keyed,
            vec![(String::from("demo/a"), vec![4])],
            "the data outlives the binding"
        );
    }

    #[test]
    fn a_backend_that_cannot_list_refuses_the_storage() {
        let host = FakeHost::default();
        assert!(matches!(
            StorageService::declare_with_backend(
                &host,
                &config("demo/**"),
                [0x01].into(),
                Unlistable
            ),
            Err(StorageServiceError::BackendUnreadable(StorageReadError))
        ));
        assert_eq!(
            host.live(),
            (0, 0),
            "nothing is declared over an unread medium"
        );
    }

    #[test]
    fn dropping_the_storage_undeclares_both() {
        let host = FakeHost::default();
        let storage = StorageService::declare(&host, &config("demo/**"), [0x01].into()).unwrap();
        assert_eq!(host.live(), (1, 1));
        drop(storage);
        assert_eq!(host.live(), (0, 0));
    }

    #[test]
    fn the_shared_state_is_the_state_the_storage_captures_into() {
        let host = FakeHost::default();
        let storage = StorageService::declare(&host, &config("demo/**"), [0x01].into()).unwrap();
        let shared = storage.shared_state();
        host.publish(
            &Sample::new_put("demo/a", vec![6])
                .with_timestamp(ts(10, 1))
                .record(),
        );
        let seen = shared.with(|st| st.get_newest(Some("demo/a")).unwrap().map(|d| d.payload));
        assert_eq!(seen, Some(vec![6]));
    }

    #[cfg(feature = "storage-mgr-strip-prefix")]
    #[test]
    fn a_mounted_storage_holds_keys_relative_to_its_mount() {
        let host = FakeHost::default();
        let mut mounted = config("home/kitchen/**");
        mounted.strip_prefix = Some("home/kitchen".into());
        let storage = StorageService::declare(&host, &mounted, [0x01].into()).unwrap();
        host.publish(
            &Sample::new_put("home/kitchen/temp", vec![21])
                .with_timestamp(ts(10, 1))
                .record(),
        );
        storage.with_state(|st| {
            assert!(st.get_newest(Some("temp")).unwrap().is_some());
            assert!(st.get_newest(Some("home/kitchen/temp")).unwrap().is_none());
        });
        assert_eq!(
            host.ask("home/kitchen/*").keyed,
            vec![(String::from("home/kitchen/temp"), vec![21])],
            "the answer restores the full key"
        );
    }

    #[test]
    fn apply_sample_put_uses_the_carried_timestamp_not_the_fallback() {
        let mut state = fresh();
        let sample = Sample::new_put("demo/a", vec![1, 2, 3]).with_timestamp(ts(10, 1));
        state.apply_sample(&sample.record(), || {
            panic!("fallback must not run for a stamped sample")
        });
        let stored = state
            .get_newest(Some("demo/a"))
            .unwrap()
            .expect("stored after put");
        assert_eq!(stored.payload, vec![1, 2, 3]);
        assert_eq!(stored.timestamp, ts(10, 1));
    }

    #[test]
    fn apply_sample_put_without_timestamp_uses_the_fallback() {
        let mut state = fresh();
        let sample = Sample::new_put("demo/a", vec![9]);
        state.apply_sample(&sample.record(), || ts(7, 9));
        let stored = state
            .get_newest(Some("demo/a"))
            .unwrap()
            .expect("stored after put");
        assert_eq!(
            stored.timestamp,
            ts(7, 9),
            "the fallback stamp versions the value"
        );
    }

    #[test]
    fn apply_sample_del_removes_through_the_gate() {
        let mut state = fresh();
        state.apply_sample(
            &Sample::new_put("demo/a", vec![1])
                .with_timestamp(ts(10, 1))
                .record(),
            || unreachable!(),
        );
        state.apply_sample(
            &Sample::new_del("demo/a").with_timestamp(ts(20, 1)).record(),
            || unreachable!(),
        );
        assert!(
            state.get_newest(Some("demo/a")).unwrap().is_none(),
            "del removed the value"
        );
    }

    #[test]
    fn apply_sample_routes_outdated_through_the_gate() {
        let mut state = fresh();
        state.apply_sample(
            &Sample::new_put("demo/a", vec![9])
                .with_timestamp(ts(100, 1))
                .record(),
            || unreachable!(),
        );
        state.apply_sample(
            &Sample::new_put("demo/a", vec![1])
                .with_timestamp(ts(1, 1))
                .record(),
            || unreachable!(),
        );
        let stored = state.get_newest(Some("demo/a")).unwrap().unwrap();
        assert_eq!(stored.payload, vec![9], "outdated put dropped");
        assert_eq!(stored.timestamp, ts(100, 1), "newer value retained");
    }

    #[test]
    fn answer_query_wildcard_replies_each_matching_key_under_its_own_keyexpr() {
        let mut state = fresh();
        assert_eq!(
            state
                .process_put(Some("demo/a"), vec![1], None, ts(10, 1))
                .unwrap(),
            StorageInsertionResult::Inserted
        );
        state
            .process_put(Some("demo/b"), vec![2], None, ts(10, 1))
            .unwrap();
        state
            .process_put(Some("other/c"), vec![3], None, ts(10, 1))
            .unwrap();

        let mut out = RecordingReplyOut::default();
        state.answer_into(&query("demo/*"), &mut out);

        let mut got = out.keyed;
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            got,
            vec![
                (String::from("demo/a"), vec![1]),
                (String::from("demo/b"), vec![2]),
            ],
            "each reply carries its own concrete keyexpr; other/c is not matched"
        );
    }

    #[test]
    fn answer_query_exact_key_replies_the_single_value() {
        let mut state = fresh();
        state
            .process_put(Some("demo/a"), vec![42], None, ts(10, 1))
            .unwrap();
        let mut out = RecordingReplyOut::default();
        state.answer_into(&query("demo/a"), &mut out);
        assert_eq!(out.keyed, vec![(String::from("demo/a"), vec![42])]);
    }

    #[test]
    fn answer_query_does_not_reply_a_deleted_key() {
        let mut state = fresh();
        state
            .process_put(Some("demo/a"), vec![1], None, ts(10, 1))
            .unwrap();
        state.process_delete(Some("demo/a"), ts(20, 1)).unwrap();
        let mut out = RecordingReplyOut::default();
        state.answer_into(&query("demo/**"), &mut out);
        assert!(out.keyed.is_empty(), "a deleted key is not replied");
    }

    #[cfg(feature = "storage-history")]
    mod history {
        use super::*;
        use crate::storage_history::HistoryStorage;

        fn put(state: &mut StorageState<HistoryStorage>, payload: u8, time: u64) {
            state.apply_sample(
                &Sample::new_put("demo/a", vec![payload])
                    .with_timestamp(ts(time, 1))
                    .record(),
                || unreachable!(),
            );
        }

        fn delete(state: &mut StorageState<HistoryStorage>, time: u64) {
            state.apply_sample(
                &Sample::new_del("demo/a")
                    .with_timestamp(ts(time, 1))
                    .record(),
                || unreachable!(),
            );
        }

        #[test]
        fn answer_query_replies_every_version_of_a_history_all_key() {
            let mut state = StorageState::new(HistoryStorage::new()).unwrap();
            // An older version arrives out of order.
            put(&mut state, 3, 30);
            put(&mut state, 1, 10);
            put(&mut state, 2, 20);

            let mut out = RecordingReplyOut::default();
            state.answer_into(&query("demo/a"), &mut out);
            assert_eq!(
                out.keyed,
                vec![
                    (String::from("demo/a"), vec![1]),
                    (String::from("demo/a"), vec![2]),
                    (String::from("demo/a"), vec![3]),
                ],
                "History::All replies every version, oldest first"
            );
        }

        #[test]
        fn answer_query_replies_nothing_after_a_delete_even_for_an_older_replay() {
            let mut state = StorageState::new(HistoryStorage::new()).unwrap();
            put(&mut state, 3, 30);
            delete(&mut state, 40);
            // Older than the delete: accepted by the gate-free All path, shadowed by the tombstone.
            put(&mut state, 2, 20);

            let mut out = RecordingReplyOut::default();
            state.answer_into(&query("demo/a"), &mut out);
            assert!(
                out.keyed.is_empty(),
                "neither the deleted value nor the older replay is replied: {:?}",
                out.keyed
            );
            assert!(out.stamped.is_empty());
        }

        #[test]
        fn answer_query_replies_versions_above_a_tombstone_only() {
            let mut state = StorageState::new(HistoryStorage::new()).unwrap();
            put(&mut state, 3, 30);
            delete(&mut state, 40);
            put(&mut state, 5, 50);

            let mut out = RecordingReplyOut::default();
            state.answer_into(&query("demo/a"), &mut out);
            assert_eq!(
                out.keyed,
                vec![(String::from("demo/a"), vec![5])],
                "only the version after the tombstone is replied"
            );
        }

        #[test]
        fn answer_query_stamps_each_version_with_its_value_encoding_and_timestamp() {
            let mut state = StorageState::new(HistoryStorage::new()).unwrap();
            state.apply_sample(
                &Sample::new_put("demo/a", vec![1])
                    .with_timestamp(ts(10, 1))
                    .with_encoding(EncodingHint {
                        packed_id: 4,
                        schema: None,
                    })
                    .record(),
                || unreachable!(),
            );
            put(&mut state, 2, 20);

            let mut out = RecordingReplyOut::default();
            state.answer_into(&query("demo/a"), &mut out);
            assert_eq!(
                out.stamped,
                vec![
                    (String::from("demo/a"), Some(4), 10, vec![1]),
                    (String::from("demo/a"), None, 20, vec![2]),
                ],
                "each version reply carries its own encoding and timestamp, in order"
            );
        }
    }
}
