//
// Copyright (c) 2025 ZettaScale Technology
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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-shm 1.10.2, file
// src/shm/mod.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).

use std::{fmt::Display, num::NonZeroUsize, ops::Deref};

use num_traits::Unsigned;

#[cfg(all(target_os = "windows", not(miri)))]
mod windows;
#[cfg(all(target_os = "windows", not(miri)))]
use windows as platform;
#[cfg(all(
    any(target_os = "freebsd", target_os = "linux", target_os = "macos"),
    not(miri)
))]
pub mod unix;
#[cfg(all(
    any(target_os = "freebsd", target_os = "linux", target_os = "macos"),
    not(miri)
))]
pub use unix as platform;
// The interpreter has no shared memory of the host: a run there keeps its segments in the process.
#[cfg(miri)]
pub mod interpreted {
    //! The segments of a run under the interpreter, which has no POSIX shared memory: each is a
    //! zeroed allocation of the process, kept by its id while a handle of it stands, so an open of an
    //! id reaches the memory its maker writes, as each mapping of one segment does.

    use std::{
        alloc::{alloc_zeroed, dealloc, Layout},
        num::NonZeroUsize,
        ptr::NonNull,
        sync::{Mutex, MutexGuard, PoisonError},
    };

    use super::{SegmentCreateError, SegmentID, SegmentOpenError, ShmCreateResult, ShmOpenResult};

    /// The alignment of a mapping, a page, which code over a segment may rely on.
    const PAGE: usize = 4096;

    /// `ENOENT`: an open of an id no segment has.
    const NO_ENTRY: u32 = 2;

    /// `ENOMEM`: a length no allocation holds.
    const NO_MEMORY: u32 = 12;

    /// A segment of the process and the handles of it that stand.
    struct Held {
        id: u64,
        at: NonNull<u8>,
        len: NonZeroUsize,
        handles: usize,
    }

    // SAFETY: the record is moved and read only under `HELD`'s lock; the memory it names is reached
    // by the handles, as the memory of a mapping is.
    unsafe impl Send for Held {}

    static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

    fn held() -> MutexGuard<'static, Vec<Held>> {
        HELD.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub struct SegmentImpl<ID: SegmentID> {
        at: NonNull<u8>,
        len: NonZeroUsize,
        id: ID,
    }

    impl<ID: SegmentID> std::fmt::Debug for SegmentImpl<ID> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SegmentImpl")
                .field("len", &self.len)
                .field("at", &self.at)
                .field("id", &self.id.into())
                .finish()
        }
    }

    impl<ID: SegmentID> SegmentImpl<ID> {
        pub fn create(id: ID, len: NonZeroUsize) -> ShmCreateResult<Self> {
            let mut held = held();
            if held.iter().any(|segment| segment.id == id.into()) {
                return Err(SegmentCreateError::SegmentExists);
            }
            let layout = Layout::from_size_align(len.get(), PAGE)
                .map_err(|_| SegmentCreateError::OsError(NO_MEMORY))?;
            // SAFETY: the layout's size is the length, which is not zero.
            let at = NonNull::new(unsafe { alloc_zeroed(layout) })
                .ok_or(SegmentCreateError::OsError(NO_MEMORY))?;
            held.push(Held {
                id: id.into(),
                at,
                len,
                handles: 1,
            });
            Ok(Self { at, len, id })
        }

        pub fn open(id: ID) -> ShmOpenResult<Self> {
            let mut held = held();
            let segment = held
                .iter_mut()
                .find(|segment| segment.id == id.into())
                .ok_or(SegmentOpenError::OsError(NO_ENTRY))?;
            segment.handles += 1;
            Ok(Self {
                at: segment.at,
                len: segment.len,
                id,
            })
        }

        /// A segment of the process stands only while a handle of it does, so none is left behind.
        pub fn ensure_not_persistent(_id: ID) {}

        pub fn id(&self) -> ID {
            self.id
        }

        pub fn len(&self) -> NonZeroUsize {
            self.len
        }

        pub fn as_ptr(&self) -> *mut u8 {
            self.at.as_ptr()
        }
    }

    impl<ID: SegmentID> Drop for SegmentImpl<ID> {
        fn drop(&mut self) {
            let mut held = held();
            let Some(at) = held.iter().position(|segment| segment.id == self.id.into()) else {
                return;
            };
            held[at].handles -= 1;
            if held[at].handles == 0 {
                let gone = held.swap_remove(at);
                // SAFETY: `create` allocated the memory with this layout, and no handle reaches it now.
                unsafe {
                    dealloc(
                        gone.at.as_ptr(),
                        Layout::from_size_align_unchecked(gone.len.get(), PAGE),
                    )
                };
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn len(n: usize) -> NonZeroUsize {
            NonZeroUsize::new(n).expect("not zero")
        }

        /// An open of an id reaches the bytes its maker wrote, a second making of the id is refused,
        /// and the id is free once its last handle goes. Turned red by an open that allocates memory
        /// of its own, or by a drop that frees the memory while a handle of it stands.
        #[test]
        fn an_open_reaches_the_makers_bytes_until_the_last_handle_goes() {
            const ID: u32 = 0x5eed_0001;
            let made = SegmentImpl::<u32>::create(ID, len(64)).expect("made");
            assert_eq!(made.as_ptr().addr() % PAGE, 0, "aligned as a mapping is");
            // SAFETY: inside the segment's length, which nothing else reaches.
            unsafe { made.as_ptr().add(63).write(0xa5) };
            assert!(matches!(
                SegmentImpl::<u32>::create(ID, len(64)),
                Err(SegmentCreateError::SegmentExists)
            ));
            let opened = SegmentImpl::<u32>::open(ID).expect("opened");
            assert_eq!((opened.id(), opened.len()), (ID, len(64)));
            drop(made);
            // SAFETY: as above; the opened handle keeps the memory.
            assert_eq!(unsafe { opened.as_ptr().add(63).read() }, 0xa5);
            drop(opened);
            assert!(matches!(
                SegmentImpl::<u32>::open(ID),
                Err(SegmentOpenError::OsError(NO_ENTRY))
            ));
        }
    }
}
#[cfg(miri)]
pub use interpreted as platform;
#[cfg(all(
    not(target_os = "windows"),
    not(any(target_os = "freebsd", target_os = "linux", target_os = "macos"))
))]
compile_error!("shared_memory isnt implemented for this platform...");

#[derive(Debug)]
pub enum SegmentCreateError {
    SegmentExists,
    OsError(u32),
}

#[derive(Debug)]
pub enum SegmentOpenError {
    OsError(u32),
    InvalidatedSegment,
}

pub type ShmCreateResult<T> = core::result::Result<T, SegmentCreateError>;
pub type ShmOpenResult<T> = core::result::Result<T, SegmentOpenError>;

pub trait SegmentID: Unsigned + Display + Copy + Send + Into<u64> + 'static {}
impl<T: Unsigned + Display + Copy + Send + Into<u64> + 'static> SegmentID for T {}

pub struct Segment<ID: SegmentID> {
    inner: platform::SegmentImpl<ID>,
}

impl<ID: SegmentID> Eq for Segment<ID> {}

impl<ID: SegmentID> PartialEq for Segment<ID> {
    fn eq(&self, other: &Self) -> bool {
        self.inner.id() == other.inner.id()
    }
}

impl<ID: SegmentID> std::fmt::Debug for Segment<ID> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Segment").field(&self.inner).finish()
    }
}

impl<ID: SegmentID> Segment<ID> {
    pub fn create(id: ID, len: NonZeroUsize) -> ShmCreateResult<Self> {
        crate::init::raise_nofile_soft_limit_to_hard_limit_once();

        let inner = platform::SegmentImpl::create(id, len)?;
        Ok(Self { inner })
    }

    pub fn open(id: ID) -> ShmOpenResult<Self> {
        crate::init::raise_nofile_soft_limit_to_hard_limit_once();

        let inner = platform::SegmentImpl::open(id)?;
        Ok(Self { inner })
    }

    #[allow(unused_variables)]
    pub fn ensure_not_persistent(id: ID) {
        crate::init::raise_nofile_soft_limit_to_hard_limit_once();

        #[cfg(not(target_os = "windows"))]
        platform::SegmentImpl::ensure_not_persistent(id);
    }
}

impl<ID: SegmentID> Deref for Segment<ID> {
    type Target = platform::SegmentImpl<ID>;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
