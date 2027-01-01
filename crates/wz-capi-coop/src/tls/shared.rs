// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a host's sessions share of the secret material a secure channel is made of: an identity
//! or a pre-shared key is made once for the sessions that are open with it, and wiped with the
//! last of them.
//!
//! The table holds no count of its own: a row names its value by a pointer, and the value's drop
//! takes its row out, on whichever thread lets go of it last. So a value ends when the last policy
//! and the last session made of it are dropped, and an open that comes after makes another. An open
//! that finds a value takes its count in the same step, under the table's lock: either it holds the
//! value and the last session's drop is no longer the last, or it finds none.

use alloc::vec::Vec;
use core::marker::PhantomData;
use core::ptr::NonNull;

use wz_heap::Block;
use wz_platform::os::Mutex;
use wz_platform::secret_bytes::SecretBytes;
use wz_runtime_coop::kept::Shared;
use wz_session_core::bounded::heap_copy;

use super::HostTlsError;

/// A value the library made of a secret, held by a count: one of its holders.
pub struct OpenValue<T: 'static>(Shared<Made<T>>);

impl<T> Clone for OpenValue<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> AsRef<T> for OpenValue<T> {
    fn as_ref(&self) -> &T {
        &self.0.value
    }
}

/// A value and the table its drop takes its row out of.
struct Made<T: 'static> {
    value: T,
    table: &'static OpenMaterial<T>,
}

impl<T> Drop for Made<T> {
    fn drop(&mut self) {
        end_row(&self.table.0, NonNull::from(&*self).cast());
    }
}

/// What one value was made of, which an open is compared with to share it. It names no type of
/// value, so the tables of every kind of value are searched and let go of by the same bodies.
struct Row {
    /// The `Made<T>` of the table's `T`, whose place stands while its row is here: its drop takes the
    /// row out first.
    at: NonNull<()>,
    /// What names the value and is no secret: a certificate chain, a pre-shared key's identity.
    public: Vec<u8>,
    secret: SecretBytes,
}

// SAFETY: a row reaches its value by taking a count of it, and hands that holder to the thread that
// asks, as a `Shared` sent there would be: its table is shared between threads only where such a
// `Shared` is (`OpenMaterial`'s second field).
unsafe impl Send for Row {}

type ValueRows = Block<Vec<Row>>;

/// The values the open sessions hold, by what each was made of; none until the first is asked for,
/// so a static of it is zero, and a library's file holds none of its bytes.
pub(crate) struct OpenMaterial<T: 'static>(Mutex<Option<ValueRows>>, PhantomData<Shared<T>>);

/// The row of the value at `at` taken out of `table`, if it has one.
#[inline(never)]
fn end_row(table: &Mutex<Option<ValueRows>>, at: NonNull<()>) {
    let mut rows = table.lock();
    let row = rows.as_mut().and_then(|rows| {
        let row = rows.iter().position(|row| row.at == at)?;
        Some(rows.swap_remove(row))
    });
    // What the value was made of goes once the table is let go of.
    drop(rows);
    drop(row);
}

/// The rows of `table`, made with its first; `None` where the heap has no room for them.
fn rows_of(table: &mut Option<ValueRows>) -> Option<&mut ValueRows> {
    if table.is_none() {
        *table = Some(Block::try_new(Vec::new()).ok()?);
    }
    table.as_mut()
}

/// Copies of `public` and `secret` for one row more of `rows`, which has room for it after; `None`
/// where the heap has no room for any of them.
#[inline(never)]
fn room_for_row(
    rows: &mut ValueRows,
    public: &[u8],
    secret: &SecretBytes,
) -> Option<(Vec<u8>, SecretBytes)> {
    rows.try_reserve(1).ok()?;
    Some((heap_copy(public)?, secret.try_clone()?))
}

impl<T> OpenMaterial<T> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None), PhantomData)
    }

    /// The value of `public` and `secret` that a session holds, or else the one `make` makes now;
    /// nothing is kept of one it refuses to make, or the heap has no room for.
    pub(crate) fn of<E, M>(
        &'static self,
        public: &[u8],
        secret: &SecretBytes,
        make: impl FnOnce() -> Result<T, HostTlsError<E, M>>,
    ) -> Result<OpenValue<T>, HostTlsError<E, M>> {
        let mut table = self.0.lock();
        let rows = rows_of(&mut table).ok_or(HostTlsError::NoMemory)?;
        let found = rows
            .iter()
            .filter(|row| row.public == public && row.secret == *secret)
            // SAFETY: a row of this table names a `Made<T>`, whose place stands while the row is in
            // the table, which is locked.
            .find_map(|row| unsafe { Shared::retain_live(row.at.cast::<Made<T>>()) });
        if let Some(value) = found {
            return Ok(OpenValue(value));
        }
        let (public, secret) = room_for_row(rows, public, secret).ok_or(HostTlsError::NoMemory)?;
        let made = Made {
            value: make()?,
            table: self,
        };
        match Shared::try_boxed(made) {
            Ok(value) => {
                rows.push(Row {
                    at: Shared::as_ptr(&value).cast(),
                    public,
                    secret,
                });
                Ok(OpenValue(value))
            }
            Err(made) => {
                // Its drop looks for its row.
                drop(table);
                drop(made);
                Err(HostTlsError::NoMemory)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use alloc::boxed::Box;

    /// Why a value is not made, of a channel that says nothing of its own.
    type Refused = HostTlsError<&'static str>;

    /// A table for the test's life, as a channel's static is for the program's.
    fn table<T>() -> &'static OpenMaterial<T> {
        Box::leak(Box::new(OpenMaterial::new()))
    }

    /// Whether `table` names no value.
    fn is_empty<T>(table: &OpenMaterial<T>) -> bool {
        table.0.lock().as_ref().is_none_or(|rows| rows.is_empty())
    }

    /// A value that counts itself in `live` for as long as it lives.
    struct Counted(&'static core::sync::atomic::AtomicUsize);

    impl Counted {
        fn new(live: &'static core::sync::atomic::AtomicUsize) -> Result<Self, Refused> {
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
    /// public half, has a value of its own, and the table names none once all are gone. Turned red
    /// by a table that holds a count itself, one that finds a value by half of what it was made of,
    /// one that never finds any, or a drop that leaves its row.
    #[test]
    fn a_value_is_shared_by_the_open_sessions_and_ends_with_the_last() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static LIVE: AtomicUsize = AtomicUsize::new(0);
        let live = || LIVE.load(Ordering::SeqCst);
        let shared = table();
        let key = SecretBytes::from(b"a key".to_vec());
        let open = |public: &[u8], key: &SecretBytes| {
            let made = shared.of(public, key, || Counted::new(&LIVE));
            made.expect("a value")
        };
        let first = open(b"chain", &key);
        let second = open(b"chain", &SecretBytes::from(b"a key".to_vec()));
        assert!(
            Shared::ptr_eq(&first.0, &second.0),
            "one value for two sessions"
        );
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
        assert!(is_empty(shared));
    }

    /// A value that could not be made leaves nothing behind, and the next open tries again. Turned
    /// red by a table that keeps an entry of a refused value.
    #[test]
    fn a_refused_value_is_not_kept() {
        let shared = table::<u32>();
        let key = SecretBytes::from(b"a key".to_vec());
        let refused = shared.of(b"chain", &key, || Err(Refused::Tls("refused")));
        assert_eq!(refused.err(), Some(Refused::Tls("refused")));
        assert!(is_empty(shared));
        let made = shared.of(b"chain", &key, || Ok::<_, Refused>(7));
        assert!(made.is_ok_and(|made| *made.as_ref() == 7));
    }

    /// Each allocation of the making of a value refused alone: the value is refused for want of
    /// memory with nothing of it left, or is made whole: the table's own block, the value's row, its
    /// text, its key's copy and its block. Turned red by a block asked for by a door that ends the program, a value
    /// the heap refused that keeps its row, or one dropped while the table is locked (the test never
    /// ends).
    #[test]
    fn a_value_is_whole_or_refused_at_each_allocation_refused_alone() {
        use crate::tests::redial_heap::refused_at;

        let key = SecretBytes::from(b"a key".to_vec());
        for given in 0.. {
            let shared = table::<u32>();
            let mut made = None;
            let (_, reached) = refused_at(given, || {
                made = Some(shared.of(b"chain", &key, || Ok::<_, Refused>(7)));
            });
            let made = made.expect("the making answered");
            assert_eq!(made.as_ref().err().is_some(), reached, "allocation {given}");
            match made {
                Ok(value) => assert_eq!(*value.as_ref(), 7),
                Err(refused) => assert_eq!(refused, Refused::NoMemory, "allocation {given}"),
            }
            assert!(is_empty(shared), "allocation {given}");
            if !reached {
                assert_eq!(given, 5, "CONTROL: each was asked for");
                break;
            }
        }
    }
}

/// Every interleaving, up to the model checker's bound, of the last session's close with an open
/// of the same material, and with a handshake or a link's teardown still under way on another
/// thread.
#[cfg(all(test, feature = "model"))]
mod searches {
    use super::*;

    use alloc::boxed::Box;

    use wz_host_sync::atomic::{AtomicU32, Ordering};
    use wz_host_sync::model::check;
    use wz_host_sync::spawn_fn;

    /// The material as a session reads it: a word its drop wipes, each reach a point where
    /// another thread may run.
    struct Material(AtomicU32);

    /// What the word reads while the material stands.
    const KEY: u32 = 0x5ec2_e75e;

    impl Material {
        fn made() -> Result<Self, HostTlsError<()>> {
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

    type Table = &'static OpenMaterial<Material>;

    /// A table of one search, given back at its end by [`end`].
    fn table() -> Table {
        Box::leak(Box::new(OpenMaterial::new()))
    }

    /// The table names no value, and goes.
    fn end(table: Table) {
        let left = table.0.lock().as_ref().map_or(0, |rows| rows.len());
        assert_eq!(left, 0, "a value outlived its last session");
        // SAFETY: the box `table` leaked, whose values and threads are gone.
        drop(unsafe { Box::from_raw(core::ptr::from_ref(table).cast_mut()) });
    }

    fn open(table: Table) -> OpenValue<Material> {
        let key = SecretBytes::from(b"a key".to_vec());
        table.of(b"chain", &key, Material::made).expect("a value")
    }

    fn read(made: &OpenValue<Material>) {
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
            let table = table();
            let closing = open(table);
            let opener = spawn_fn(move || {
                let made = open(table);
                read(&made);
                read(&made);
            })
            .expect("a thread of the model");
            read(&closing);
            drop(closing);
            opener.join();
            end(table);
        });
    }

    /// The last session's owner closes while its link is in a handshake on another thread, or
    /// being torn down there, and a third opens again: the link reads whole material to its end,
    /// and it is wiped once, by whichever lets go last. Turned red by a link that borrows the
    /// material without a count of it.
    #[test]
    fn a_link_under_way_keeps_the_material_of_a_session_that_closed() {
        check(|| {
            let table = table();
            let owner = open(table);
            let link = {
                let presented = owner.clone();
                spawn_fn(move || {
                    read(&presented);
                    read(&presented);
                })
                .expect("a thread of the model")
            };
            drop(owner);
            let again = open(table);
            read(&again);
            link.join();
            read(&again);
            drop(again);
            end(table);
        });
    }
}
