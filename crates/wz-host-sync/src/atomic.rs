// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The atomic types of a protocol built on atomics alone (a view claimed once by a
//! compare-and-swap, a word read under `Acquire`), whose interleavings the model checker is to
//! search.
//!
//! In every build but one with the model checker (`model`) these are `core`'s own types, so a
//! library pays nothing for taking them from here. With the model, each is `core`'s type in a
//! wrapper of the same layout whose load, store and read-modify-write is, on a thread of a model's
//! run, a point where another thread may run and an access the model judges by a memory-order
//! model (`crate::model`, "Atomics"): a load may read any store of its location that no store it
//! happens after hides, so a stale read the hardware may make is a schedule the search reaches. On
//! a thread of no run each is `core`'s operation.
//!
//! The wrappers carry the operations of `core`'s types that a protocol uses; a build with the model
//! that calls one they do not carry fails to compile rather than run unmodelled. A weak
//! compare-and-swap fails only where the strong one would. `get_mut` and `as_ptr` reach the value
//! outside the model: the next access through the model starts that location's history from the
//! value it finds.

#[cfg(not(all(any(unix, windows), feature = "model")))]
pub use core::sync::atomic::{
    fence, AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, AtomicU16, AtomicU32, AtomicU8,
    AtomicUsize, Ordering,
};

pub use core::sync::atomic::compiler_fence;
#[cfg(all(
    target_has_atomic = "64",
    not(all(any(unix, windows), feature = "model"))
))]
pub use core::sync::atomic::{AtomicI64, AtomicU64};

#[cfg(all(any(unix, windows), feature = "model"))]
pub use modelled::*;

#[cfg(all(any(unix, windows), feature = "model"))]
mod modelled {
    pub use core::sync::atomic::Ordering;

    use crate::model;

    /// As `core`'s `fence`; on a thread of a model's run, a fence of the memory-order model.
    pub fn fence(order: Ordering) {
        if !model::atomic_fence(order) {
            core::sync::atomic::fence(order);
        }
    }

    /// `core::sync::atomic::AtomicPtr`, whose accesses the model checker judges on a thread of a
    /// model's run.
    #[repr(transparent)]
    pub struct AtomicPtr<T>(core::sync::atomic::AtomicPtr<T>);

    impl<T> AtomicPtr<T> {
        /// As `core`'s `new`.
        pub const fn new(pointer: *mut T) -> Self {
            Self(core::sync::atomic::AtomicPtr::new(pointer))
        }

        fn location(&self) -> usize {
            core::ptr::from_ref(self) as usize
        }

        fn latest(&self) -> u64 {
            (self.0.load(Ordering::SeqCst) as usize).to_word()
        }

        fn set(&self, word: u64) {
            self.0
                .store(usize::from_word(word) as *mut T, Ordering::SeqCst);
        }

        /// As `core`'s `get_mut`, outside the model.
        pub fn get_mut(&mut self) -> &mut *mut T {
            self.0.get_mut()
        }

        /// As `core`'s `into_inner`.
        pub fn into_inner(self) -> *mut T {
            let this = core::mem::ManuallyDrop::new(self);
            model::atomic_forget(this.location());
            this.0.load(Ordering::SeqCst)
        }

        /// As `core`'s `load`.
        pub fn load(&self, order: Ordering) -> *mut T {
            match model::atomic_load(self.location(), &|| self.latest(), order) {
                Some(word) => usize::from_word(word) as *mut T,
                None => self.0.load(order),
            }
        }

        /// As `core`'s `store`.
        pub fn store(&self, pointer: *mut T, order: Ordering) {
            let modelled = model::atomic_store(
                self.location(),
                &|| self.latest(),
                &|word| self.set(word),
                (pointer as usize).to_word(),
                order,
            );
            if !modelled {
                self.0.store(pointer, order);
            }
        }

        /// As `core`'s `swap`.
        pub fn swap(&self, pointer: *mut T, order: Ordering) -> *mut T {
            match self.modelled(|_| Some(pointer), order, failure_of(order)) {
                Some(Ok(old) | Err(old)) => old,
                None => self.0.swap(pointer, order),
            }
        }

        /// As `core`'s `compare_exchange`.
        pub fn compare_exchange(
            &self,
            current: *mut T,
            new: *mut T,
            success: Ordering,
            failure: Ordering,
        ) -> Result<*mut T, *mut T> {
            match self.modelled(|old| (old == current).then_some(new), success, failure) {
                Some(read) => read,
                None => self.0.compare_exchange(current, new, success, failure),
            }
        }

        /// As `core`'s `compare_exchange_weak`; in the model it fails only where the strong one
        /// would.
        pub fn compare_exchange_weak(
            &self,
            current: *mut T,
            new: *mut T,
            success: Ordering,
            failure: Ordering,
        ) -> Result<*mut T, *mut T> {
            match self.modelled(|old| (old == current).then_some(new), success, failure) {
                Some(read) => read,
                None => self.0.compare_exchange_weak(current, new, success, failure),
            }
        }

        fn modelled(
            &self,
            next: impl FnOnce(*mut T) -> Option<*mut T>,
            success: Ordering,
            failure: Ordering,
        ) -> Option<Result<*mut T, *mut T>> {
            let pointer = |word: u64| usize::from_word(word) as *mut T;
            model::atomic_rmw(
                self.location(),
                &|| self.latest(),
                &|word| self.set(word),
                |word| next(pointer(word)).map(|new| (new as usize).to_word()),
                success,
                failure,
            )
            .map(|read| read.map(pointer).map_err(pointer))
        }
    }

    impl<T> Drop for AtomicPtr<T> {
        /// As the integer types' drop.
        fn drop(&mut self) {
            model::atomic_forget(self.location());
        }
    }

    impl<T> Default for AtomicPtr<T> {
        fn default() -> Self {
            Self::new(core::ptr::null_mut())
        }
    }

    impl<T> core::fmt::Debug for AtomicPtr<T> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            core::fmt::Debug::fmt(&self.0, f)
        }
    }

    /// The ordering of the load of a read-modify-write that fails, as `core`'s swap
    /// and arithmetic derive it from the ordering of the whole.
    fn failure_of(order: Ordering) -> Ordering {
        match order {
            Ordering::Release => Ordering::Relaxed,
            Ordering::AcqRel => Ordering::Acquire,
            other => other,
        }
    }

    /// A value an atomic holds, as the model keeps it: a word of 64 bits.
    trait Word: Copy {
        fn to_word(self) -> u64;
        /// The value `to_word` made `word` from.
        fn from_word(word: u64) -> Self;
    }

    /// `Word` of a type whose `as` casts to and from `u64` are each other's inverse over its
    /// values (a sign-extension undone by a truncation for a signed type).
    macro_rules! word_by_cast {
        ($($value:ty),*) => {
            $(
                impl Word for $value {
                    fn to_word(self) -> u64 {
                        self as u64
                    }

                    fn from_word(word: u64) -> Self {
                        word as $value
                    }
                }
            )*
        };
    }

    word_by_cast!(u8, u16, u32, usize, i32, isize);
    #[cfg(target_has_atomic = "64")]
    word_by_cast!(i64);

    #[cfg(target_has_atomic = "64")]
    impl Word for u64 {
        fn to_word(self) -> u64 {
            self
        }

        fn from_word(word: u64) -> Self {
            word
        }
    }

    impl Word for bool {
        fn to_word(self) -> u64 {
            u64::from(self)
        }

        fn from_word(word: u64) -> Self {
            word != 0
        }
    }

    /// One atomic type of `core` in a wrapper the model sees: `$name` over `core`'s `$name`
    /// holding `$value`, carried in the model as a `Word`.
    macro_rules! modelled_atomic {
        ($name:ident, $value:ty) => {
            #[doc = concat!("`core::sync::atomic::", stringify!($name), "`, whose accesses the model checker judges on a thread of a model's run.")]
            #[repr(transparent)]
            pub struct $name(core::sync::atomic::$name);

            impl $name {
                /// As `core`'s `new`.
                pub const fn new(value: $value) -> Self {
                    Self(core::sync::atomic::$name::new(value))
                }

                /// The location the model keeps this atomic's stores under.
                fn location(&self) -> usize {
                    core::ptr::from_ref(self) as usize
                }

                /// The value the latest store left, which the model's history of the location ends
                /// with unless something wrote past the model.
                fn latest(&self) -> u64 {
                    self.0.load(Ordering::SeqCst).to_word()
                }

                fn set(&self, word: u64) {
                    self.0.store(<$value>::from_word(word), Ordering::SeqCst);
                }

                /// A read-modify-write through the model on a thread of a run: `next` of the value
                /// read, or `None` for one that writes nothing (a compare-and-swap that fails).
                fn modelled(
                    &self,
                    next: impl FnOnce($value) -> Option<$value>,
                    success: Ordering,
                    failure: Ordering,
                ) -> Option<Result<$value, $value>> {
                    model::atomic_rmw(
                        self.location(),
                        &|| self.latest(),
                        &|word| self.set(word),
                        |word| next(<$value>::from_word(word)).map(Word::to_word),
                        success,
                        failure,
                    )
                    .map(|read| read.map(<$value>::from_word).map_err(<$value>::from_word))
                }

                /// As `core`'s `get_mut`, outside the model.
                pub fn get_mut(&mut self) -> &mut $value {
                    self.0.get_mut()
                }

                /// As `core`'s `into_inner`.
                pub fn into_inner(self) -> $value {
                    let this = core::mem::ManuallyDrop::new(self);
                    model::atomic_forget(this.location());
                    this.0.load(Ordering::SeqCst)
                }

                /// As `core`'s `as_ptr`, outside the model.
                pub const fn as_ptr(&self) -> *mut $value {
                    self.0.as_ptr()
                }

                /// As `core`'s `load`.
                pub fn load(&self, order: Ordering) -> $value {
                    match model::atomic_load(self.location(), &|| self.latest(), order) {
                        Some(word) => <$value>::from_word(word),
                        None => self.0.load(order),
                    }
                }

                /// As `core`'s `store`.
                pub fn store(&self, value: $value, order: Ordering) {
                    let modelled = model::atomic_store(
                        self.location(),
                        &|| self.latest(),
                        &|word| self.set(word),
                        value.to_word(),
                        order,
                    );
                    if !modelled {
                        self.0.store(value, order);
                    }
                }

                /// As `core`'s `swap`.
                pub fn swap(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|_| Some(value), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.swap(value, order),
                    }
                }

                /// As `core`'s `compare_exchange`.
                pub fn compare_exchange(
                    &self,
                    current: $value,
                    new: $value,
                    success: Ordering,
                    failure: Ordering,
                ) -> Result<$value, $value> {
                    match self.modelled(|old| (old == current).then_some(new), success, failure) {
                        Some(read) => read,
                        None => self.0.compare_exchange(current, new, success, failure),
                    }
                }

                /// As `core`'s `compare_exchange_weak`; in the model it fails only where the strong
                /// one would.
                pub fn compare_exchange_weak(
                    &self,
                    current: $value,
                    new: $value,
                    success: Ordering,
                    failure: Ordering,
                ) -> Result<$value, $value> {
                    match self.modelled(|old| (old == current).then_some(new), success, failure) {
                        Some(read) => read,
                        None => self.0.compare_exchange_weak(current, new, success, failure),
                    }
                }

                /// As `core`'s `try_update`.
                pub fn try_update(
                    &self,
                    set_order: Ordering,
                    fetch_order: Ordering,
                    mut next: impl FnMut($value) -> Option<$value>,
                ) -> Result<$value, $value> {
                    let mut previous = self.load(fetch_order);
                    while let Some(value) = next(previous) {
                        match self.compare_exchange_weak(previous, value, set_order, fetch_order) {
                            Ok(read) => return Ok(read),
                            Err(read) => previous = read,
                        }
                    }
                    Err(previous)
                }
            }

            impl Drop for $name {
                /// The location's stores go with it, so a value made later at its address starts a
                /// history of its own.
                fn drop(&mut self) {
                    model::atomic_forget(self.location());
                }
            }

            impl Default for $name {
                fn default() -> Self {
                    Self::new(<$value>::default())
                }
            }

            impl From<$value> for $name {
                fn from(value: $value) -> Self {
                    Self::new(value)
                }
            }

            impl core::fmt::Debug for $name {
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    core::fmt::Debug::fmt(&self.0, f)
                }
            }
        };
    }

    /// The bitwise and arithmetic read-modify-writes of an integer type of `modelled_atomic`.
    macro_rules! modelled_integer {
        ($name:ident, $value:ty) => {
            modelled_atomic!($name, $value);

            impl $name {
                /// As `core`'s `fetch_add`, wrapping.
                pub fn fetch_add(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(
                        |old| Some(old.wrapping_add(value)),
                        order,
                        failure_of(order),
                    ) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_add(value, order),
                    }
                }

                /// As `core`'s `fetch_sub`, wrapping.
                pub fn fetch_sub(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(
                        |old| Some(old.wrapping_sub(value)),
                        order,
                        failure_of(order),
                    ) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_sub(value, order),
                    }
                }

                /// As `core`'s `fetch_and`.
                pub fn fetch_and(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|old| Some(old & value), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_and(value, order),
                    }
                }

                /// As `core`'s `fetch_nand`.
                pub fn fetch_nand(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|old| Some(!(old & value)), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_nand(value, order),
                    }
                }

                /// As `core`'s `fetch_or`.
                pub fn fetch_or(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|old| Some(old | value), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_or(value, order),
                    }
                }

                /// As `core`'s `fetch_xor`.
                pub fn fetch_xor(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|old| Some(old ^ value), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_xor(value, order),
                    }
                }

                /// As `core`'s `fetch_max`.
                pub fn fetch_max(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|old| Some(old.max(value)), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_max(value, order),
                    }
                }

                /// As `core`'s `fetch_min`.
                pub fn fetch_min(&self, value: $value, order: Ordering) -> $value {
                    match self.modelled(|old| Some(old.min(value)), order, failure_of(order)) {
                        Some(Ok(old) | Err(old)) => old,
                        None => self.0.fetch_min(value, order),
                    }
                }
            }
        };
    }

    modelled_integer!(AtomicU8, u8);
    modelled_integer!(AtomicU16, u16);
    modelled_integer!(AtomicU32, u32);
    modelled_integer!(AtomicUsize, usize);
    modelled_integer!(AtomicI32, i32);
    modelled_integer!(AtomicIsize, isize);
    #[cfg(target_has_atomic = "64")]
    modelled_integer!(AtomicU64, u64);
    #[cfg(target_has_atomic = "64")]
    modelled_integer!(AtomicI64, i64);

    modelled_atomic!(AtomicBool, bool);

    impl AtomicBool {
        /// As `core`'s `fetch_and`.
        pub fn fetch_and(&self, value: bool, order: Ordering) -> bool {
            match self.modelled(|old| Some(old & value), order, failure_of(order)) {
                Some(Ok(old) | Err(old)) => old,
                None => self.0.fetch_and(value, order),
            }
        }

        /// As `core`'s `fetch_nand`.
        pub fn fetch_nand(&self, value: bool, order: Ordering) -> bool {
            match self.modelled(|old| Some(!(old & value)), order, failure_of(order)) {
                Some(Ok(old) | Err(old)) => old,
                None => self.0.fetch_nand(value, order),
            }
        }

        /// As `core`'s `fetch_or`.
        pub fn fetch_or(&self, value: bool, order: Ordering) -> bool {
            match self.modelled(|old| Some(old | value), order, failure_of(order)) {
                Some(Ok(old) | Err(old)) => old,
                None => self.0.fetch_or(value, order),
            }
        }

        /// As `core`'s `fetch_xor`.
        pub fn fetch_xor(&self, value: bool, order: Ordering) -> bool {
            match self.modelled(|old| Some(old ^ value), order, failure_of(order)) {
                Some(Ok(old) | Err(old)) => old,
                None => self.0.fetch_xor(value, order),
            }
        }
    }
}
