// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a host's sessions share of the secret material a secure channel is made of: an identity
//! or a pre-shared key is made once for the sessions that are open with it, and wiped with the
//! last of them.
//!
//! The table holds no count of its own ([`Weak`]), so a value ends when the last policy and the
//! last session made of it are dropped, on whichever thread that is, and an open that comes after
//! makes another. An open that finds a value takes its count in the same step: either it holds the
//! value and the last session's drop is no longer the last, or it finds none.

use alloc::boxed::Box;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

use wz_platform::os::Mutex;
use wz_platform::secret_bytes::SecretBytes;

/// A value the library made of a secret, beside what it was made of, which an open is compared
/// with to share it.
pub(crate) struct Made<T> {
    value: T,
    /// What names the value and is no secret: a certificate chain, a pre-shared key's identity.
    public: Vec<u8>,
    secret: SecretBytes,
}

impl<T> Made<T> {
    fn is_of(&self, public: &[u8], secret: &SecretBytes) -> bool {
        self.public == public && self.secret == *secret
    }
}

impl<T> AsRef<T> for Made<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

/// The values the open sessions hold, by what each was made of; none until the first is asked for,
/// so a static of it is zero, and a library's file holds none of its bytes.
pub(crate) struct OpenMaterial<T>(Mutex<Option<OpenValues<T>>>);

type OpenValues<T> = Box<Vec<Weak<Made<T>>>>;

impl<T> OpenMaterial<T> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// The value of `public` and `secret` that a session holds, or else the one `make` makes now;
    /// nothing is kept of one it refuses to make.
    pub(crate) fn of<E>(
        &self,
        public: &[u8],
        secret: &SecretBytes,
        make: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<Made<T>>, E> {
        let mut held = self.0.lock();
        let held = held.get_or_insert_default();
        held.retain(|made| made.strong_count() > 0);
        let found = held
            .iter()
            .filter_map(Weak::upgrade)
            .find(|made| made.is_of(public, secret));
        if let Some(made) = found {
            return Ok(made);
        }
        let made = Arc::new(Made {
            value: make()?,
            public: public.to_vec(),
            secret: secret.clone(),
        });
        held.push(Arc::downgrade(&made));
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use core::convert::Infallible;

    /// A value that counts itself in `live` for as long as it lives.
    struct Counted(&'static core::sync::atomic::AtomicUsize);

    impl Counted {
        fn new(live: &'static core::sync::atomic::AtomicUsize) -> Result<Self, Infallible> {
            live.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            Ok(Self(live))
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_sub(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Two opens of one secret share one value, which stays until the last lets go and is then
    /// dropped, not kept for the program; the next open makes another. Another secret, or another
    /// public half, has a value of its own. Turned red by a table that holds a count itself, one
    /// that finds a value by half of what it was made of, or one that never finds any.
    #[test]
    fn a_value_is_shared_by_the_open_sessions_and_ends_with_the_last() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static LIVE: AtomicUsize = AtomicUsize::new(0);
        let live = || LIVE.load(Ordering::SeqCst);
        let shared = OpenMaterial::new();
        let key = SecretBytes::from(b"a key".to_vec());
        let open = |public: &[u8], key: &SecretBytes| {
            let Ok(made) = shared.of(public, key, || Counted::new(&LIVE));
            made
        };
        let first = open(b"chain", &key);
        let second = open(b"chain", &SecretBytes::from(b"a key".to_vec()));
        assert!(Arc::ptr_eq(&first, &second), "one value for two sessions");
        assert_eq!(live(), 1);
        let other_key = open(b"chain", &SecretBytes::from(b"b key".to_vec()));
        let other_chain = open(b"other", &key);
        assert_eq!(live(), 3, "each of its own");
        drop((other_key, other_chain, first));
        assert_eq!(live(), 1, "held by the session left");
        drop(second);
        assert_eq!(live(), 0, "gone with the last session");
        let again = open(b"chain", &key);
        assert_eq!(live(), 1, "made again");
        drop(again);
        assert_eq!(live(), 0);
    }

    /// A value that could not be made leaves nothing behind, and the next open tries again. Turned
    /// red by a table that keeps an entry of a refused value.
    #[test]
    fn a_refused_value_is_not_kept() {
        let shared: OpenMaterial<u32> = OpenMaterial::new();
        let key = SecretBytes::from(b"a key".to_vec());
        assert_eq!(
            shared.of(b"chain", &key, || Err("refused")).err(),
            Some("refused")
        );
        assert!(shared.0.lock().as_ref().is_none_or(|held| held.is_empty()));
        let made = shared.of(b"chain", &key, || Ok::<_, Infallible>(7));
        assert!(made.is_ok_and(|made| *(*made).as_ref() == 7));
    }
}

/// Every interleaving, up to the model checker's bound, of the last session's close with an open
/// of the same material, and with a handshake or a link's teardown still under way on another
/// thread.
#[cfg(all(test, feature = "model"))]
mod searches {
    use super::*;

    use core::convert::Infallible;

    use wz_host_sync::atomic::{AtomicU32, Ordering};
    use wz_host_sync::model::check;
    use wz_host_sync::spawn_fn;

    /// The material as a session reads it: a word its drop wipes, each reach a point where
    /// another thread may run.
    struct Material(AtomicU32);

    /// What the word reads while the material stands.
    const KEY: u32 = 0x5ec2_e75e;

    impl Material {
        fn made() -> Result<Self, Infallible> {
            Ok(Self(AtomicU32::new(KEY)))
        }

        fn read(&self) {
            assert_eq!(self.0.load(Ordering::Relaxed), KEY, "read after its wipe");
        }
    }

    impl Drop for Material {
        fn drop(&mut self) {
            assert_eq!(self.0.swap(0, Ordering::Relaxed), KEY, "wiped twice");
        }
    }

    type Table = Arc<OpenMaterial<Material>>;

    fn open(table: &Table) -> Arc<Made<Material>> {
        let key = SecretBytes::from(b"a key".to_vec());
        let Ok(made) = table.of(b"chain", &key, Material::made);
        made
    }

    fn read(made: &Made<Material>) {
        let material: &Material = made.as_ref();
        material.read();
    }

    /// One session closes while another opens with the same material: whichever comes first, the
    /// open has a whole value for as long as it holds it, and once both have closed no value is
    /// left. Turned red by a table that hands out a value without taking its count in the step
    /// that finds it, or one that keeps a count.
    #[test]
    fn a_close_beside_an_open_leaves_the_opened_session_its_material() {
        check(|| {
            let table: Table = Arc::new(OpenMaterial::new());
            let closing = open(&table);
            let opener = {
                let table = Arc::clone(&table);
                spawn_fn(move || {
                    let made = open(&table);
                    read(&made);
                    read(&made);
                })
                .expect("a thread of the model")
            };
            read(&closing);
            drop(closing);
            opener.join();
            let held = table.0.lock();
            assert!(
                held.iter()
                    .flat_map(|held| held.iter())
                    .all(|made| made.strong_count() == 0),
                "a value outlived its last session"
            );
        });
    }

    /// The last session's owner closes while its link is in a handshake on another thread, or
    /// being torn down there, and a third opens again: the link reads whole material to its end,
    /// and it is wiped once, by whichever lets go last. Turned red by a link that borrows the
    /// material without a count of it.
    #[test]
    fn a_link_under_way_keeps_the_material_of_a_session_that_closed() {
        check(|| {
            let table: Table = Arc::new(OpenMaterial::new());
            let owner = open(&table);
            let link = {
                let presented = Arc::clone(&owner);
                spawn_fn(move || {
                    read(&presented);
                    read(&presented);
                })
                .expect("a thread of the model")
            };
            drop(owner);
            let again = open(&table);
            read(&again);
            link.join();
            read(&again);
            drop(again);
            let held = table.0.lock();
            assert!(
                held.iter()
                    .flat_map(|held| held.iter())
                    .all(|made| made.strong_count() == 0),
                "a value outlived its last session"
            );
        });
    }
}
