// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The network interfaces a link names as the ones its local address sits on, as its subject
//! keeps them ([`super::LinkSubject::interfaces`]).
//!
//! Every storage profile holds them in place, a table of [`caps::LINK_INTERFACES`] names of
//! [`caps::LINK_INTERFACE_NAME_BYTES`] bytes in each link: a link is made whenever a peer dials,
//! long after the session opened, and the session takes nothing from the heap after its open. The
//! table holds the list to the bounds the runtime lends ([`InterfaceBounds`]), which are at most
//! the build's, so it never refuses what the bounds admit. A stack
//! that names more interfaces than the bounds hold, or a longer name, leaves the set untold rather
//! than cut short: a rule narrowed by interfaces reads an untold set as matching, and a part of the
//! set as a definite answer it is not.

use core::fmt;

use crate::bounded::{BoundedString, BoundedVec, Static};
use crate::caps;
use crate::process_limits::ProcessRows;

/// One interface name as a link keeps it.
type Name = BoundedString<{ caps::LINK_INTERFACE_NAME_BYTES }, Static>;

/// The most a link keeps of the interfaces its stack names, as the runtime lends it
/// ([`ProcessRows::link_interfaces`], [`ProcessRows::link_interface_name_bytes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterfaceBounds {
    /// The interfaces one link names at most.
    pub count: usize,
    /// The bytes of one interface name at most.
    pub name_bytes: usize,
}

impl InterfaceBounds {
    /// The bounds of a runtime that states nothing: the build's.
    pub const BUILD: Self = Self::of(&ProcessRows::BUILD);

    /// The bounds `rows` lend a link, each already at most the build's.
    pub const fn of(rows: &ProcessRows) -> Self {
        Self {
            count: rows.link_interfaces,
            name_bytes: rows.link_interface_name_bytes,
        }
    }

    /// Whether a list of `count` names, the longest `longest` bytes, is inside the bounds.
    const fn holds(&self, count: usize, longest: usize) -> bool {
        count <= self.count && longest <= self.name_bytes
    }
}

/// The interfaces a link names, each once, in the order its stack first named it.
#[derive(Default)]
pub struct InterfaceNames {
    names: BoundedVec<Name, { caps::LINK_INTERFACES }, Static>,
}

impl InterfaceNames {
    /// No interface: what a link of a family that sits on none states (a Unix socket, a pipe).
    pub const NONE: Self = Self {
        names: BoundedVec::new_static(),
    };

    /// What `ask` names, each name once, within `bounds`: `None` where the stack could not say
    /// (`ask` answers `false`), and where it named more interfaces than `bounds` hold or a name
    /// longer than they hold, since the part kept would read as the whole set.
    pub fn collect(
        bounds: InterfaceBounds,
        ask: impl FnOnce(&mut dyn FnMut(&str)) -> bool,
    ) -> Option<Self> {
        let mut names = Self::NONE;
        let mut whole = true;
        let answered = ask(&mut |name: &str| {
            if whole && !names.contains(name) {
                whole = names.keep(bounds, name);
            }
        });
        (answered && whole).then_some(names)
    }

    /// The one interface `name` a link's family states (a vsock's pseudo-interface, a serial
    /// line's device), or one its locator names; `None` where `bounds` do not hold it.
    pub fn one(bounds: InterfaceBounds, name: &str) -> Option<Self> {
        let mut names = Self::NONE;
        names.keep(bounds, name).then_some(names)
    }

    /// How many interfaces it names.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Whether it names none: a definite answer that the link sits on no interface.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Whether it names `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.iter().any(|held| held == name)
    }

    /// Whether `bounds` hold it: no more interfaces than they count, none named longer.
    pub fn within(&self, bounds: InterfaceBounds) -> bool {
        let longest = self.iter().map(str::len).max().unwrap_or(0);
        bounds.holds(self.len(), longest)
    }

    /// The names `listed`, each once, within `bounds`, as [`Self::collect`] keeps what a stack
    /// names: `None` past them.
    pub fn listed<'a>(
        bounds: InterfaceBounds,
        listed: impl IntoIterator<Item = &'a str>,
    ) -> Option<Self> {
        Self::collect(bounds, |each| {
            listed.into_iter().for_each(each);
            true
        })
    }

    /// The names, in the order they were first named.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(|name| name.as_str())
    }

    /// Keeps `name` after the others, where `bounds` hold the list with it; whether it did.
    fn keep(&mut self, bounds: InterfaceBounds, name: &str) -> bool {
        if !bounds.holds(self.len().saturating_add(1), name.len()) {
            return false;
        }
        let mut kept = Name::new_static();
        kept.push_str(name).is_ok() && self.names.push(kept).is_ok()
    }
}

impl Clone for InterfaceNames {
    fn clone(&self) -> Self {
        let mut names = Self::NONE;
        for name in self.iter() {
            // The build's bounds hold every list a runtime's lent bounds held.
            names.keep(InterfaceBounds::BUILD, name);
        }
        names
    }
}

impl PartialEq for InterfaceNames {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for InterfaceNames {}

impl fmt::Debug for InterfaceNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two interfaces of names of at most five bytes. A build whose limits hold fewer fails these
    /// tests by name rather than passing them unrun.
    fn two_short() -> InterfaceBounds {
        let bounds = InterfaceBounds {
            count: 2,
            name_bytes: 5,
        };
        let build = InterfaceBounds::BUILD;
        assert!(
            build.count >= bounds.count && build.name_bytes >= bounds.name_bytes,
            "the build holds {} interface name(s) of {} byte(s), under the {} of {} these tests \
             read (LINK_INTERFACES, LINK_INTERFACE_NAME_BYTES)",
            build.count,
            build.name_bytes,
            bounds.count,
            bounds.name_bytes
        );
        bounds
    }

    /// The names are held in place, so keeping and copying them takes nothing from the heap: a
    /// set of the build's bounds is as large as the table of them, which a list on the heap is not.
    #[test]
    fn the_names_are_held_in_place() {
        assert!(
            core::mem::size_of::<InterfaceNames>()
                >= caps::LINK_INTERFACES * caps::LINK_INTERFACE_NAME_BYTES
        );
    }

    /// A runtime that states nothing lends a link the build's bounds.
    #[test]
    fn the_build_bounds_are_the_builds_values() {
        assert_eq!(
            InterfaceBounds::BUILD,
            InterfaceBounds {
                count: caps::LINK_INTERFACES,
                name_bytes: caps::LINK_INTERFACE_NAME_BYTES,
            }
        );
    }

    /// Each name the stack gives is kept once, in the order it first gave it, as a stack whose
    /// table holds an entry per address names an interface once per entry.
    #[test]
    fn each_name_is_kept_once_in_the_order_first_named() {
        let bounds = two_short();
        let names = InterfaceNames::collect(bounds, |each| {
            each("eth0");
            each("lo");
            each("eth0");
            true
        })
        .expect("two names inside the bounds");
        assert!(names.iter().eq(["eth0", "lo"]));
        assert_eq!(names.len(), 2);
        assert!(names.contains("lo"));
        assert!(!names.contains("wlan0"));
    }

    /// A stack that cannot say leaves the set untold, which is not the definite empty set of a
    /// stack that says none.
    #[test]
    fn a_stack_that_cannot_say_is_told_apart_from_one_that_says_none() {
        let bounds = two_short();
        assert_eq!(InterfaceNames::collect(bounds, |_| false), None);
        let none = InterfaceNames::collect(bounds, |_| true).expect("a definite answer");
        assert!(none.is_empty());
        assert_eq!(none, InterfaceNames::NONE);
    }

    /// One interface more than the bounds hold, or a name longer than they hold, leaves the set
    /// untold rather than the part of it that fit.
    #[test]
    fn a_set_past_the_bounds_is_untold_not_cut_short() {
        let bounds = two_short();
        let three = InterfaceNames::collect(bounds, |each| {
            each("eth0");
            each("eth1");
            each("eth2");
            true
        });
        assert_eq!(three, None, "one interface past the count");
        let long = InterfaceNames::collect(bounds, |each| {
            each("eth0");
            each("enp0s31f6");
            true
        });
        assert_eq!(long, None, "one name past the bytes");
        assert_eq!(
            InterfaceNames::one(bounds, "vsock").map(|names| names.len()),
            Some(1)
        );
        assert_eq!(InterfaceNames::one(bounds, "ttyUSB0"), None);
    }

    /// A set is within the bounds that hold its count and its longest name, and a subject held to
    /// lower bounds no longer tells a set past them, while an empty set stays a definite answer.
    #[test]
    fn a_set_held_to_lower_bounds_is_no_longer_told() {
        use crate::link::{LinkKind, LinkSubject};
        let bounds = two_short();
        let names = InterfaceNames::listed(bounds, ["eth0", "lo"]).expect("inside the bounds");
        assert!(names.within(bounds));
        let one = InterfaceBounds { count: 1, ..bounds };
        assert!(!names.within(one), "one interface past the count");
        let short = InterfaceBounds {
            name_bytes: 3,
            ..bounds
        };
        assert!(!names.within(short), "one name past the bytes");
        let mut subject = LinkSubject::ip(LinkKind::Tcp, Some(names.clone()));
        subject.hold_interfaces_to(bounds);
        assert_eq!(subject.interfaces, Some(names));
        subject.hold_interfaces_to(one);
        assert_eq!(subject.interfaces, None);
        let nothing = InterfaceBounds {
            count: 0,
            name_bytes: 0,
        };
        let mut piped = LinkSubject::addressless(LinkKind::Unixpipe, InterfaceNames::NONE);
        piped.hold_interfaces_to(nothing);
        assert_eq!(piped.interfaces, Some(InterfaceNames::NONE));
    }

    /// A copy names what the original names, in its order.
    #[test]
    fn a_copy_names_the_same_interfaces() {
        let bounds = two_short();
        let names = InterfaceNames::collect(bounds, |each| {
            each("lo");
            each("eth0");
            true
        })
        .expect("two names inside the bounds");
        let copy = names.clone();
        assert_eq!(copy, names);
        assert!(copy.iter().eq(["lo", "eth0"]));
    }
}
