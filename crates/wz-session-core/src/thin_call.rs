// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A borrowed callback as two words: the closure's address and the one function that calls it
//! ([`thin_fn_mut!`](crate::thin_fn_mut), and [`thin_fn!`](crate::thin_fn) for a shared `Fn`).
//!
//! A `&mut dyn FnMut` points at a vtable that holds `FnOnce::call_once` beside `call_mut`,
//! because `FnOnce` is a supertrait of `FnMut`. The compiler emits that entry for every closure
//! coerced to the trait object, as a second copy of the closure's body, although a borrowed
//! callback is never called by value. A thin callback has no vtable: its one function is the
//! closure's body, and the image holds it once.
//!
//! The macro declares a named type per signature, as a signature with a borrowed argument is
//! higher-ranked over that borrow (`for<'a> FnMut(&'a [u8])`), which no single generic type over
//! an argument type can name.

/// Declare a thin callback type for one `FnMut` signature: `$name<'f>` borrows a closure of that
/// signature for `'f` (`$name::new(&mut closure)`) and calls it (`$name::call`), with no vtable.
///
/// ```ignore
/// wz_session_core::thin_fn_mut! {
///     /// What a link hands its received bytes to.
///     pub struct OnBytes: FnMut(bytes: &[u8]) -> bool;
/// }
/// ```
///
/// A signature over type parameters names them after the type's name, and their bounds, if any,
/// in brackets after the signature, as a `where` clause would hold them (a bracket ends them where
/// a macro could not tell a bound's last token from the end of the signature):
/// `struct OnRow<T>: FnMut(row: &mut T) where [T: ?Sized + Row];` declares `OnRow<'f, T>`. A
/// signature over a named lifetime, one an argument is borrowed for that the closure may keep,
/// names it first: `struct OnName<'a>: FnMut(name: &'a str);` declares `OnName<'f, 'a>`.
///
/// Like a `&'f mut dyn FnMut`, the type is neither `Send` nor `Sync`, and it holds the closure
/// mutably borrowed for as long as it lives; `reborrow` lends it on for a shorter borrow, as
/// `&mut *f` does a `&mut dyn FnMut`.
#[macro_export]
macro_rules! thin_fn_mut {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident <$($lt:lifetime),+ $(, $gen:ident)* $(,)?>:
            FnMut($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $(where [$($bound:tt)*])?;
    ) => {
        $crate::thin_fn_mut! {
            @emit [$(#[$meta])*] [$vis] $name [$($lt),+] [$($gen),*]
            ($($arg: $ty),*) [$(-> $ret)?] [$($($bound)*)?]
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident $(<$($gen:ident),+ $(,)?>)?:
            FnMut($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $(where [$($bound:tt)*])?;
    ) => {
        $crate::thin_fn_mut! {
            @emit [$(#[$meta])*] [$vis] $name [] [$($($gen),+)?]
            ($($arg: $ty),*) [$(-> $ret)?] [$($($bound)*)?]
        }
    };
    (
        @emit [$(#[$meta:meta])*] [$vis:vis] $name:ident [$($lt:lifetime),*] [$($gen:ident),*]
        ($($arg:ident: $ty:ty),*) [$(-> $ret:ty)?] [$($bound:tt)*]
    ) => {
        $(#[$meta])*
        $vis struct $name<'f, $($lt,)* $($gen,)*> where $($bound)* {
            ctx: ::core::ptr::NonNull<()>,
            call: unsafe fn(::core::ptr::NonNull<()> $(, $ty)*) $(-> $ret)?,
            borrow: ::core::marker::PhantomData<(&'f mut (), $(&$lt (),)* $(fn() -> *const $gen,)*)>,
        }

        impl<'f, $($lt,)* $($gen,)*> $name<'f, $($lt,)* $($gen,)*> where $($bound)* {
            /// Borrow `f` for as long as this callback lives.
            #[inline]
            #[allow(dead_code, reason = "a callback made over a value alone borrows no closure")]
            $vis fn new<F: FnMut($($ty),*) $(-> $ret)? + 'f>(f: &'f mut F) -> Self {
                unsafe fn call<$($lt,)* F, $($gen,)*>(
                    ctx: ::core::ptr::NonNull<()>
                    $(, $arg: $ty)*
                ) $(-> $ret)?
                where
                    F: FnMut($($ty),*) $(-> $ret)?,
                    $($bound)*
                {
                    // SAFETY: `ctx` is the `&'f mut F` `new` was given, made of `F` and not used by
                    // any other path while the callback that holds it borrows it.
                    let f = unsafe { ctx.cast::<F>().as_mut() };
                    f($($arg),*)
                }
                Self {
                    ctx: ::core::ptr::NonNull::from(f).cast::<()>(),
                    call: call::<F, $($gen,)*>,
                    borrow: ::core::marker::PhantomData,
                }
            }

            /// Borrow `held` for as long as this callback lives, each call made by `run` on it:
            /// one function for a value called in several ways, `run` matching the one asked.
            #[inline]
            #[allow(dead_code, reason = "a callback of a closure alone is made over no value")]
            $vis fn over<Held: 'f, Run>(held: &'f mut Held, run: Run) -> Self
            where
                Run: Fn(&mut Held $(, $ty)*) $(-> $ret)? + Copy,
            {
                unsafe fn call<$($lt,)* Held, Run, $($gen,)*>(
                    ctx: ::core::ptr::NonNull<()>
                    $(, $arg: $ty)*
                ) $(-> $ret)?
                where
                    Run: Fn(&mut Held $(, $ty)*) $(-> $ret)?,
                    $($bound)*
                {
                    // SAFETY: `ctx` is the `&'f mut Held` `over` was given, made of `Held` and not
                    // used by any other path while the callback that holds it borrows it.
                    let held = unsafe { ctx.cast::<Held>().as_mut() };
                    // SAFETY: `Run` has no bytes, which `over` holds at build time, and `over` was
                    // given a value of it, so any aligned address is a borrow of one.
                    let run = unsafe { ::core::ptr::NonNull::<Run>::dangling().as_ref() };
                    run(held $(, $arg)*)
                }
                const { ::core::assert!(::core::mem::size_of::<Run>() == 0, "`run` captures nothing") };
                let _ = run;
                Self {
                    ctx: ::core::ptr::NonNull::from(held).cast::<()>(),
                    call: call::<Held, Run, $($gen,)*>,
                    borrow: ::core::marker::PhantomData,
                }
            }

            /// Lend the borrowed closure on for as long as the answer lives, this callback unusable
            /// meanwhile.
            #[inline]
            #[allow(dead_code, reason = "a callback handed down whole is not lent on")]
            $vis fn reborrow(&mut self) -> $name<'_, $($lt,)* $($gen,)*> {
                $name { ctx: self.ctx, call: self.call, borrow: ::core::marker::PhantomData }
            }

            /// Call the borrowed closure.
            #[inline]
            #[allow(
                clippy::not_unsafe_ptr_arg_deref,
                reason = "the arguments go to the closure as they are; a raw pointer among them is \
                          dereferenced, if at all, by the closure's own unsafe block"
            )]
            $vis fn call(&mut self $(, $arg: $ty)*) $(-> $ret)? {
                // SAFETY: `self.call` is the `call` of the type `self.ctx` was made of (`new`,
                // `over` and `reborrow` set both together and nothing else sets either), and
                // `&mut self` makes this the one use of the borrow while it runs.
                unsafe { (self.call)(self.ctx $(, $arg)*) }
            }
        }
    };
}

/// Declare a thin callback type for one `Fn` signature, as [`thin_fn_mut!`](crate::thin_fn_mut)
/// does for `FnMut`: `$name<'f>` borrows a closure shared for `'f` (`$name::new(&closure)`),
/// calls it through a shared borrow of itself, and is `Copy`, as a `&'f dyn Fn` is.
///
/// ```ignore
/// wz_session_core::thin_fn! {
///     /// Whether a key is watched.
///     pub struct Watched: Fn(key: &str) -> bool;
/// }
/// ```
///
/// Named lifetimes, type parameters and their bounds are written as
/// [`thin_fn_mut!`](crate::thin_fn_mut) takes them. The type is neither `Send` nor `Sync`.
#[macro_export]
macro_rules! thin_fn {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident <$($lt:lifetime),+ $(, $gen:ident)* $(,)?>:
            Fn($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $(where [$($bound:tt)*])?;
    ) => {
        $crate::thin_fn! {
            @emit [$(#[$meta])*] [$vis] $name [$($lt),+] [$($gen),*]
            ($($arg: $ty),*) [$(-> $ret)?] [$($($bound)*)?]
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident $(<$($gen:ident),+ $(,)?>)?:
            Fn($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $(where [$($bound:tt)*])?;
    ) => {
        $crate::thin_fn! {
            @emit [$(#[$meta])*] [$vis] $name [] [$($($gen),+)?]
            ($($arg: $ty),*) [$(-> $ret)?] [$($($bound)*)?]
        }
    };
    (
        @emit [$(#[$meta:meta])*] [$vis:vis] $name:ident [$($lt:lifetime),*] [$($gen:ident),*]
        ($($arg:ident: $ty:ty),*) [$(-> $ret:ty)?] [$($bound:tt)*]
    ) => {
        $(#[$meta])*
        $vis struct $name<'f, $($lt,)* $($gen,)*> where $($bound)* {
            ctx: ::core::ptr::NonNull<()>,
            call: unsafe fn(::core::ptr::NonNull<()> $(, $ty)*) $(-> $ret)?,
            borrow: ::core::marker::PhantomData<(&'f (), $(&$lt (),)* $(fn() -> *const $gen,)*)>,
        }

        impl<'f, $($lt,)* $($gen,)*> ::core::clone::Clone for $name<'f, $($lt,)* $($gen,)*>
        where $($bound)*
        {
            #[inline]
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<'f, $($lt,)* $($gen,)*> ::core::marker::Copy for $name<'f, $($lt,)* $($gen,)*>
        where $($bound)*
        {
        }

        impl<'f, $($lt,)* $($gen,)*> $name<'f, $($lt,)* $($gen,)*> where $($bound)* {
            /// Borrow `f` for as long as this callback, or a copy of it, lives.
            #[inline]
            #[allow(dead_code, reason = "a callback made over a value alone borrows no closure")]
            $vis fn new<F: Fn($($ty),*) $(-> $ret)? + 'f>(f: &'f F) -> Self {
                unsafe fn call<$($lt,)* F, $($gen,)*>(
                    ctx: ::core::ptr::NonNull<()>
                    $(, $arg: $ty)*
                ) $(-> $ret)?
                where
                    F: Fn($($ty),*) $(-> $ret)?,
                    $($bound)*
                {
                    // SAFETY: `ctx` is the `&'f F` `new` was given, made of `F`; a shared borrow
                    // is all a call takes, however many copies of the callback make one.
                    let f = unsafe { ctx.cast::<F>().as_ref() };
                    f($($arg),*)
                }
                Self {
                    ctx: ::core::ptr::NonNull::from(f).cast::<()>(),
                    call: call::<F, $($gen,)*>,
                    borrow: ::core::marker::PhantomData,
                }
            }

            /// Borrow `held` for as long as this callback, or a copy of it, lives, each call made
            /// by `run` on it: one function for a value called in several ways, `run` matching the
            /// one asked. An answer may borrow from `held`.
            #[inline]
            #[allow(dead_code, reason = "a callback of a closure alone is made over no value")]
            $vis fn over<Held: 'f, Run>(held: &'f Held, run: Run) -> Self
            where
                Run: Fn(&'f Held $(, $ty)*) $(-> $ret)? + Copy,
            {
                unsafe fn call<'f, $($lt,)* Held: 'f, Run, $($gen,)*>(
                    ctx: ::core::ptr::NonNull<()>
                    $(, $arg: $ty)*
                ) $(-> $ret)?
                where
                    Run: Fn(&'f Held $(, $ty)*) $(-> $ret)?,
                    $($bound)*
                {
                    // SAFETY: `ctx` is the `&'f Held` `over` was given, made of `Held`; a shared
                    // borrow is all a call takes, and `'f` is the lender's own.
                    let held: &'f Held = unsafe { ctx.cast::<Held>().as_ref() };
                    // SAFETY: `Run` has no bytes, which `over` holds at build time, and `over` was
                    // given a value of it, so any aligned address is a borrow of one.
                    let run = unsafe { ::core::ptr::NonNull::<Run>::dangling().as_ref() };
                    run(held $(, $arg)*)
                }
                const { ::core::assert!(::core::mem::size_of::<Run>() == 0, "`run` captures nothing") };
                let _ = run;
                Self {
                    ctx: ::core::ptr::NonNull::from(held).cast::<()>(),
                    call: call::<Held, Run, $($gen,)*>,
                    borrow: ::core::marker::PhantomData,
                }
            }

            /// Call the borrowed closure.
            #[inline]
            #[allow(
                clippy::not_unsafe_ptr_arg_deref,
                reason = "the arguments go to the closure as they are; a raw pointer among them is \
                          dereferenced, if at all, by the closure's own unsafe block"
            )]
            $vis fn call(&self $(, $arg: $ty)*) $(-> $ret)? {
                // SAFETY: `self.call` is the `call` of the type `self.ctx` was made of (`new` and
                // `over` set both together and nothing else sets either), and what it is made of is
                // borrowed shared for `'f`, which this callback does not outlive.
                unsafe { (self.call)(self.ctx $(, $arg)*) }
            }
        }
    };
}

crate::thin_fn_mut! {
    /// What a reader hands each slice of bytes to, in order.
    pub struct OnBytes: FnMut(bytes: &[u8]);
}

crate::thin_fn_mut! {
    /// A step a caller hands to be run where the callee chooses: under a lock, or in a scope.
    pub struct Step: FnMut();
}

crate::thin_fn! {
    /// Whether a borrowed item is answered: what a sweep asks of each item it reads.
    pub struct Consult<K>: Fn(item: &K) -> bool where [K: ?Sized];
}

crate::thin_fn_mut! {
    /// Whether a borrowed item is taken: what a walk that looks for one asks of each it comes to.
    pub struct Accept<K>: FnMut(item: &K) -> bool where [K: ?Sized];
}

#[cfg(test)]
mod tests {
    crate::thin_fn_mut! {
        /// The bytes of each piece, and whether to go on.
        struct OnPiece: FnMut(piece: &[u8]) -> bool;
    }

    crate::thin_fn_mut! {
        /// A count added to a total, with no answer.
        struct OnCount: FnMut(count: u32, scale: u32);
    }

    crate::thin_fn_mut! {
        /// A row of some type, to change in place.
        struct OnRow<T>: FnMut(row: &mut T, by: T) where [T: core::ops::AddAssign];
    }

    fn walk(pieces: &[&[u8]], mut each: OnPiece<'_>) -> usize {
        let mut walked = 0;
        for piece in pieces {
            walked += 1;
            if !each.call(piece) {
                break;
            }
        }
        walked
    }

    /// The callback runs the closure it borrowed on each argument, in order, hands back its answer,
    /// and leaves what the closure changed to its owner. Turned red by a callback that calls
    /// another closure, drops an argument, or answers other than the closure did.
    #[test]
    fn a_thin_callback_runs_its_closure_and_hands_back_its_answer() {
        let first = [1u8, 2];
        let second = [3u8];
        let third = [4u8, 5, 6];
        let mut seen = 0usize;
        let mut lengths = [0usize; 3];
        let walked = walk(
            &[&first, &second, &third],
            OnPiece::new(&mut |piece: &[u8]| {
                lengths[seen] = piece.len();
                seen += 1;
                seen < 2
            }),
        );
        assert_eq!(walked, 2, "the walk stops where the closure answered false");
        assert_eq!(seen, 2);
        assert_eq!(lengths, [2, 1, 0]);
    }

    /// A borrowed argument may be a borrow the callback's own caller made: the signature is
    /// higher-ranked over it, as `&mut dyn FnMut(&[u8])` is. Turned red by a callback type whose
    /// argument lifetime is fixed when the callback is made.
    #[test]
    fn a_thin_callback_takes_a_borrow_made_after_it() {
        let mut total = 0usize;
        let mut each = |piece: &[u8]| {
            total += piece.iter().map(|b| usize::from(*b)).sum::<usize>();
            true
        };
        let mut callback = OnPiece::new(&mut each);
        for n in 1u8..=3 {
            let local = [n; 2];
            assert!(callback.call(&local));
        }
        assert_eq!(total, 12);
    }

    /// A signature of several arguments and no answer passes each argument in its place. Turned
    /// red by arguments handed in another order.
    #[test]
    fn a_thin_callback_of_several_arguments_passes_each_in_its_place() {
        let mut total = 0u32;
        let mut add = |count: u32, scale: u32| total += count * scale;
        let mut callback = OnCount::new(&mut add);
        callback.call(2, 10);
        callback.call(3, 100);
        assert_eq!(total, 320);
    }

    /// A signature over a type parameter calls its closure on the parameter's type. Turned red by
    /// a type parameter the callback loses between its making and its call.
    #[test]
    fn a_thin_callback_over_a_type_parameter_calls_its_closure_on_that_type() {
        let mut calls = 0u32;
        let mut bump = |row: &mut u64, by: u64| {
            *row += by;
            calls += 1;
        };
        let mut callback = OnRow::<u64>::new(&mut bump);
        let mut row = 5u64;
        callback.call(&mut row, 7);
        callback.call(&mut row, 1);
        assert_eq!(row, 13);
        assert_eq!(calls, 2);
    }

    crate::thin_fn_mut! {
        /// The length of an item of a type that may be unsized.
        struct OnLen<T>: FnMut(item: &T) -> usize where [T: ?Sized + AsRef<[u8]>];
    }

    /// A type parameter bound as unsized is called on a borrow of an unsized value. Turned red by
    /// a bound the macro drops (the parameter then has to be sized, and `str` is not).
    #[test]
    fn a_thin_callback_over_an_unsized_parameter_is_called_on_a_borrow_of_one() {
        let mut seen = 0usize;
        let mut count = |item: &str| {
            seen += 1;
            item.len()
        };
        let mut callback = OnLen::<str>::new(&mut count);
        assert_eq!(callback.call("four"), 4);
        assert_eq!(callback.call(""), 0);
        assert_eq!(seen, 2);
    }

    fn twice(mut each: OnCount<'_>) {
        each.call(1, 1);
        each.call(2, 1);
    }

    /// A callback lent on calls the closure it was lent from, and the lender calls it again once
    /// the loan ends. Turned red by a `reborrow` that hands on another closure or loses the call.
    #[test]
    fn a_reborrowed_thin_callback_calls_its_lenders_closure() {
        let mut total = 0u32;
        let mut add = |count: u32, scale: u32| total += count * scale;
        let mut callback = OnCount::new(&mut add);
        twice(callback.reborrow());
        callback.call(10, 1);
        assert_eq!(total, 13);
    }

    crate::thin_fn_mut! {
        /// A name the closure may keep for as long as the names it is read from.
        struct OnName<'a>: FnMut(name: &'a str);
    }

    /// A signature over a named lifetime lets the closure keep the borrow it is handed past the
    /// call. Turned red by a macro that makes the argument's lifetime higher-ranked (the closure
    /// then cannot store it).
    #[test]
    fn a_thin_callback_over_a_named_lifetime_lets_its_closure_keep_the_borrow() {
        let names = ["a", "bc"];
        let mut kept = [""; 2];
        let mut at = 0usize;
        let mut keep = |name| {
            kept[at] = name;
            at += 1;
        };
        let mut callback = OnName::new(&mut keep);
        for name in &names {
            callback.call(name);
        }
        assert_eq!(kept, ["a", "bc"]);
    }

    /// What a tally is asked, one step of several through one function.
    enum Ask {
        Add(u32),
        Total,
    }

    crate::thin_fn_mut! {
        /// A tally asked one step at a time.
        struct OnTally: FnMut(ask: Ask) -> u32;
    }

    /// A callback made over a value runs its one function on that value at each call, the step
    /// asked handed to it, and lends it on as one made of a closure does. Turned red by an `over`
    /// that calls on another value than the one it was made of, or drops the step.
    #[test]
    fn a_thin_callback_over_a_value_steps_that_value() {
        let mut tally = 10u32;
        let mut callback = OnTally::over(&mut tally, |tally, ask| {
            if let Ask::Add(by) = ask {
                *tally += by;
            }
            *tally
        });
        assert_eq!(callback.call(Ask::Add(2)), 12);
        assert_eq!(callback.reborrow().call(Ask::Add(3)), 15);
        assert_eq!(callback.call(Ask::Total), 15);
        assert_eq!(tally, 15);
    }

    crate::thin_fn! {
        /// The word at a place of a list, borrowed from the list.
        struct WordAt<'a>: Fn(at: usize) -> Option<&'a str>;
    }

    /// A shared callback made over a value may answer a borrow of it that outlives the callback.
    /// Turned red by an `over` whose function sees the value for the call alone.
    #[test]
    fn a_shared_thin_callback_over_a_value_answers_a_borrow_of_it() {
        let words = [
            std::string::String::from("a"),
            std::string::String::from("bc"),
        ];
        let word = {
            let at = WordAt::over(&words, |words, at| words.get(at).map(|word| word.as_str()));
            let copy = at;
            assert_eq!(copy.call(2), None);
            at.call(1)
        };
        assert_eq!(word, Some("bc"));
    }

    crate::thin_fn! {
        /// Whether a key is one of a set.
        struct Watched: Fn(key: &str) -> bool;
    }

    /// A shared thin callback is called through each of its copies, the closure borrowed once.
    /// Turned red by a copy that calls another closure than the one it was made of.
    #[test]
    fn a_shared_thin_callback_is_called_through_each_of_its_copies() {
        let watched = ["a/b", "c"];
        let is_watched = |key: &str| watched.contains(&key);
        let callback = Watched::new(&is_watched);
        let copy = callback;
        assert!(callback.call("a/b"));
        assert!(copy.call("c"));
        assert!(!copy.call("a"));
        assert!(!callback.call(""));
    }
}
