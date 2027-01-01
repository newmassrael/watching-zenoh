// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's interface table, read without `std`: the interfaces a node can join a group on, send
//! a Scout from or name in a locator's `#iface=`.
//!
//! On a POSIX host every question is a visit of its own handed to one walk, `each_interface`, over
//! the host's list, read once per question, so an image carries the visits of the questions it asks
//! and no other: the visit tests each entry and folds
//! what it keeps into the caller's own buffer, each answer once, and says when the buffer had no
//! room for one ([`Kept`]). What a question decides is told on an `InterfaceTable` made for it
//! (one row per address an interface holds, with its name, index and flags) as well as on the
//! host's list, since the table's rows are the same walk's input, and the host's answer copies no
//! row of the list and makes no list of its own. The list is read live each time: an interface that
//! comes up after the process started is in the next answer, where upstream answers from a snapshot
//! taken at its first lookup. With `interface-list-no-heap` the walk on Linux reads the kernel's
//! routing socket into a buffer of its own (`netlink`), so a question takes nothing from any heap:
//! a link made after a session opens asks one. Otherwise it walks `getifaddrs`' list, which the C
//! library takes from its own heap and is given back before the reading returns, as zenoh-pico's
//! link reads it; there a link made after the open allocates in the C library, the no-heap
//! contract's open cell, which every host but Linux with the switch keeps.
//!
//! The rules are those of the tokio runtime's host crate (`wz-host-net`'s `link_interfaces`),
//! which reads the same table for the same questions: an interface that can carry multicast is up,
//! running and `IFF_MULTICAST`; a multicast address is never an interface's own; "could not be
//! read" is an answer of its own ([`IfaceResolveError::Undetermined`], `None`) and never an empty
//! table.
//!
//! On Windows the questions an `#iface=` asks (the adapter that carries an address, the addresses
//! and the index of the adapter a name is) are read from the adapter table
//! (`GetAdaptersAddresses`), where upstream reads them, and so is the adapter of a group that leaves
//! it to the host by name; which adapter an unpinned link or a
//! scouting window takes is answered as could not be read, which leaves the socket on the interface
//! the system's routing picks, as the host crate answers it there.

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) mod request;

#[cfg(all(target_os = "linux", feature = "interface-list-no-heap"))]
mod asked;
// Without that list, what a group's receive half asks of its interface is all that asks it.
#[cfg(not(feature = "interface-list-no-heap"))]
wz_runtime_coop::with_heap_link_seams! {
    #[cfg(all(target_os = "linux", feature = "host-multicast"))]
    mod asked;
}
#[cfg(all(target_os = "linux", feature = "interface-list-no-heap"))]
mod netlink;
wz_runtime_coop::with_heap_link_seams! {
    #[cfg(all(target_os = "android", feature = "host-multicast"))]
    mod asked;
    #[cfg(all(any(target_os = "linux", target_os = "android"), feature = "host-multicast"))]
    pub(crate) mod notices;
    #[cfg(all(windows, feature = "host-multicast"))]
    #[path = "interfaces/windows_notices.rs"]
    pub(crate) mod notices;
    #[cfg(all(
        not(any(target_os = "linux", target_os = "android", windows)),
        feature = "host-multicast"
    ))]
    #[path = "interfaces/no_notices.rs"]
    pub(crate) mod notices;

    /// Say once in the process that the host gives no notice of its interfaces: a group on one asks
    /// for it at its beacons and its refused sends alone.
    #[cfg(all(any(target_os = "linux", windows), feature = "host-multicast"))]
    #[cold]
    fn no_notices_given() {
        use core::sync::atomic::{AtomicBool, Ordering};
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            wz_session_core::diag_warn!(
                "the host gives no notice of its interfaces: a group whose interface is made again \
                 is joined again at its next beacon"
            );
        }
    }
}
wz_runtime_coop::without_heap_link_seams! {
    #[cfg(feature = "host-multicast")]
    #[path = "interfaces/no_notices.rs"]
    pub(crate) mod notices;
}

#[cfg(feature = "host-multicast")]
use alloc::vec::Vec;
use core::fmt;
use core::net::{IpAddr, Ipv4Addr};

#[cfg(all(unix, feature = "host-multicast"))]
use alloc::string::String;

/// Why an interface named in a locator could not be resolved to a usable address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfaceResolveError {
    /// No interface by that name.
    NotFound,
    /// The interface is not up: pinning a group to it would leave the group silent.
    NotUp,
    /// The interface is up but has no carrier.
    NotRunning,
    /// The table could not be read, or the platform has none to read: nothing is known of the
    /// interface, and the caller decides.
    Undetermined,
}

impl fmt::Display for IfaceResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "not found",
            Self::NotUp => "not up",
            Self::NotRunning => "not running (no carrier)",
            Self::Undetermined => "could not be resolved on this platform",
        })
    }
}

/// What a question kept in the caller's buffer: its answers at the buffer's front, each once and in
/// the order the walk met them, and whether an answer was left out for want of room.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    /// How many answers the buffer holds, at its front.
    pub len: usize,
    /// Whether the walk met an answer the buffer had no room for: the buffer holds the first ones.
    pub more: bool,
}

/// An interface a multicast socket leaves by: a scouting window's asker, or a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MulticastInterface {
    /// The interface's index, 0 when the system names none, and for an interface a locator names by
    /// its IPv4 address, which is all an IPv4 socket names its interface by.
    pub index: u32,
    /// The interface's first address of the family asked for that is its own.
    pub address: IpAddr,
}

impl MulticastInterface {
    /// A slot no answer was written to, for a buffer's initial value: the IPv4 wildcard.
    pub const EMPTY: Self = Self {
        index: 0,
        address: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    };

    /// Whether a socket of the family `v6` names is pinned by it: an IPv6 socket names its interface
    /// by the index alone, and 0 would be the system's choice.
    #[cfg(any(unix, windows))]
    pub(crate) fn pins(&self, v6: bool) -> bool {
        !v6 || self.index != 0
    }
}

impl From<Ipv4Addr> for MulticastInterface {
    /// The interface that holds `address`, named by it.
    fn from(address: Ipv4Addr) -> Self {
        Self {
            index: 0,
            address: IpAddr::V4(address),
        }
    }
}

/// The caller's buffer a question folds its answers into.
struct Fold<'b, T> {
    out: &'b mut [T],
    kept: Kept,
}

impl<'b, T: Copy> Fold<'b, T> {
    /// An empty answer over `out`.
    fn new(out: &'b mut [T]) -> Self {
        Self {
            out,
            kept: Kept::default(),
        }
    }

    /// The answers kept so far.
    fn held(&self) -> &[T] {
        self.out.get(..self.kept.len).unwrap_or_default()
    }

    /// Keep `item` after the others unless one of them is the `same` answer by what its question
    /// tells its answers apart by; with no room left, say that an answer was left out.
    fn keep(&mut self, item: T, same: impl Fn(&T) -> bool) {
        if self.held().iter().any(same) {
            return;
        }
        match self.out.get_mut(self.kept.len) {
            Some(slot) => {
                *slot = item;
                self.kept.len = self.kept.len.saturating_add(1);
            }
            None => self.kept.more = true,
        }
    }
}

/// One row of the table: one address an interface holds, or none for an entry of the interface
/// that carries no IP address (the link-layer entry a POSIX table lists for every interface).
#[cfg(all(unix, feature = "host-multicast"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceRow {
    /// The interface's name.
    pub name: String,
    /// The interface's index, 0 when the system named none.
    pub index: u32,
    /// `IFF_UP`.
    pub up: bool,
    /// `IFF_RUNNING`: the interface has a carrier.
    pub running: bool,
    /// `IFF_MULTICAST`.
    pub multicast: bool,
    /// `IFF_LOOPBACK`.
    pub loopback: bool,
    /// The IP address of this row, `None` for a row of another family.
    pub address: Option<IpAddr>,
}

#[cfg(all(unix, feature = "host-multicast"))]
impl InterfaceRow {
    /// The row as an entry of the system's list reads.
    fn entry(&self) -> Entry<'_> {
        Entry {
            name: self.name.as_bytes(),
            index: Some(self.index),
            up: self.up,
            running: self.running,
            multicast: self.multicast,
            loopback: self.loopback,
            address: self.address,
        }
    }
}

/// One entry of the system's list, read where the list holds it: a row with its name borrowed,
/// which is what a question that keeps no row needs.
#[cfg(unix)]
#[derive(Clone, Copy)]
struct Entry<'a> {
    name: &'a [u8],
    /// The interface's index where the row holds it; `None` for an entry of the host's list,
    /// whose index is asked of the system only by a question that reads it
    /// ([`Self::interface_index`]).
    index: Option<u32>,
    up: bool,
    running: bool,
    multicast: bool,
    // Read by a group that leaves its interface to the host alone.
    #[cfg(feature = "host-multicast")]
    loopback: bool,
    address: Option<IpAddr>,
}

#[cfg(unix)]
impl Entry<'_> {
    /// Whether the entry's interface can carry multicast: up, running and `IFF_MULTICAST`.
    fn carries_multicast(&self) -> bool {
        self.up && self.running && self.multicast
    }

    /// The entry's interface index, 0 when the system names none: the row's own, or asked of the
    /// system by the entry's name.
    fn interface_index(&self) -> u32 {
        match self.index {
            Some(index) => index,
            None => index_of_name_bytes(self.name),
        }
    }

    /// The entry's address when it is the interface's own and not a group it joined.
    fn unicast(&self) -> Option<&IpAddr> {
        self.address
            .as_ref()
            .filter(|address| !address.is_multicast())
    }
}

/// Where a question's entries come from: the host's list (`each_interface`) or a table's rows
/// ([`InterfaceTable`]), each entry handed to the visit in order. `false`, the visit not called,
/// when the entries could not be read.
#[cfg(unix)]
type Source<'s> = &'s dyn Fn(&mut dyn FnMut(Entry<'_>)) -> bool;

/// What a walk saw of the interface a question names: whether an entry of it was listed, and
/// whether any of its entries said it is up and running.
#[cfg(any(unix, windows))]
#[derive(Default)]
struct Seen {
    found: bool,
    up: bool,
    running: bool,
}

#[cfg(any(unix, windows))]
impl Seen {
    /// Note an entry of the interface, `up` and `running` as it says.
    fn note(&mut self, up: bool, running: bool) {
        self.found = true;
        self.up |= up;
        self.running |= running;
    }

    /// Whether a join by the name of an interface whose entry says it is `up` and `running` and
    /// holds `held` is refused for none of what an interface named by an endpoint is refused for:
    /// what a choice of an interface for a group is judged by, so none is chosen that its join
    /// refuses.
    #[cfg(feature = "host-multicast")]
    fn joins_by_name(up: bool, running: bool, held: MulticastInterface, v6: bool) -> bool {
        let mut seen = Self::default();
        seen.note(up, running);
        seen.usable().is_ok() && held.address.is_ipv6() == v6 && held.pins(v6)
    }

    /// Why the interface answers with nothing: absent, down or without a carrier, refused in that
    /// order as upstream refuses it; `Ok` when it is there, up and running.
    fn usable(&self) -> Result<(), IfaceResolveError> {
        if !self.found {
            return Err(IfaceResolveError::NotFound);
        }
        if !self.up {
            return Err(IfaceResolveError::NotUp);
        }
        if !self.running {
            return Err(IfaceResolveError::NotRunning);
        }
        Ok(())
    }
}

/// Which interfaces a question of the walk takes an address of.
#[cfg(unix)]
#[derive(Clone, Copy)]
enum Asked<'n> {
    /// Every one that can carry multicast.
    Multicast,
    /// Every one that is up, whatever its carrier and its multicast flag.
    Up,
    /// Every one that can carry multicast, by an address that is not a loopback's.
    Routable,
    /// The one of this name, refused where it is absent, down or without a carrier.
    Named(&'n [u8]),
}

/// The first address of the family `v6` names of every interface `source` lists that `asked`
/// takes, one for each interface with its index, folded into `out`: an entry is taken when no
/// answer of its interface's index was, so the walk keeps no list of names and makes none.
/// [`IfaceResolveError::Undetermined`] when the entries could not be read. The one body of a
/// scouting window's question, an unpinned link's and an `#iface=`'s, out of line: in line each
/// carried the walk's visit of its own. See [`InterfaceTable`] for each one's rule.
#[cfg(unix)]
#[inline(never)]
fn interfaces_in(
    source: Source<'_>,
    asked: Asked<'_>,
    v6: bool,
    out: &mut [MulticastInterface],
) -> Result<Kept, IfaceResolveError> {
    let mut fold = Fold::new(out);
    // What a name asks the walk to show; a question that names none has nothing to show.
    let named = match asked {
        Asked::Named(name) => Some(name),
        Asked::Multicast | Asked::Up | Asked::Routable => None,
    };
    let unnamed = named.is_none();
    let mut seen = Seen {
        found: unnamed,
        up: unnamed,
        running: unnamed,
    };
    let read = source(&mut |entry: Entry<'_>| {
        if let Asked::Named(name) = asked {
            if entry.name != name {
                return;
            }
            seen.note(entry.up, entry.running);
        } else if matches!(asked, Asked::Up) {
            if !entry.up {
                return;
            }
        } else if !entry.carries_multicast() {
            return;
        }
        let Some(&address) = entry.unicast().filter(|address| address.is_ipv6() == v6) else {
            return;
        };
        if matches!(asked, Asked::Routable) && address.is_loopback() {
            return;
        }
        let index = entry.interface_index();
        fold.keep(MulticastInterface { index, address }, |held| {
            held.index == index
        });
    });
    if !read {
        return Err(IfaceResolveError::Undetermined);
    }
    seen.usable()?;
    Ok(fold.kept)
}

/// The first interface `source` lists that `asked` takes, `Ok(None)` when none holds an address
/// of the family `v6` names ([`interfaces_in`]). Out of line in a build that joins groups: the
/// interface an endpoint names and the one an unpinned link takes are asked by it, each once as a
/// link opens, where a build without groups has the first asker alone.
#[cfg(unix)]
#[cfg_attr(feature = "host-multicast", inline(never))]
fn first_interface_in(
    source: Source<'_>,
    asked: Asked<'_>,
    v6: bool,
) -> Result<Option<MulticastInterface>, IfaceResolveError> {
    let mut first = [MulticastInterface::EMPTY];
    let kept = interfaces_in(source, asked, v6, &mut first)?;
    Ok(first.first().copied().filter(|_| kept.len != 0))
}

/// Hand `name` the name of the first interface `source` lists that is fit for a group of the family
/// `v6` names: one that is `IFF_MULTICAST` and no loopback, whose join by its name is not refused
/// ([`Seen::joins_by_name`]). `name` is called once at the most, and not where an interface is
/// called `word`, which is the one a group that writes the word names.
#[cfg(all(unix, feature = "host-multicast"))]
fn name_group_interface_in(source: Source<'_>, word: &str, v6: bool, name: &mut dyn FnMut(&str)) {
    let called = first_interface_in(source, Asked::Named(word.as_bytes()), v6);
    if called != Err(IfaceResolveError::NotFound) {
        return;
    }
    let mut named = false;
    source(&mut |entry: Entry<'_>| {
        if named || !entry.multicast || entry.loopback {
            return;
        }
        let joins = entry.unicast().is_some_and(|&address| {
            let index = entry.interface_index();
            let held = MulticastInterface { index, address };
            Seen::joins_by_name(entry.up, entry.running, held, v6)
        });
        if !joins {
            return;
        }
        if let Ok(text) = core::str::from_utf8(entry.name) {
            named = true;
            name(text);
        }
    });
}

/// The index of every interface `source` lists that holds `address`, folded into `out`; an index
/// is read only of an entry that holds the address, and the unspecified address reads no entry.
/// `None` when the entries could not be read. See [`InterfaceTable::indices_of_address`] for the
/// rule.
// Out of line: a judge of a configured address asks it of each, and carried the fold at each.
#[cfg(unix)]
#[inline(never)]
fn indices_of_address_in(source: Source<'_>, address: IpAddr, out: &mut [u32]) -> Option<Kept> {
    if address.is_unspecified() {
        return Some(Kept::default());
    }
    let address = address.to_canonical();
    let mut fold = Fold::new(out);
    let read = source(&mut |entry: Entry<'_>| {
        if entry.address != Some(address) {
            return;
        }
        let index = entry.interface_index();
        if index != 0 {
            fold.keep(index, |held| *held == index);
        }
    });
    read.then_some(fold.kept)
}

/// The name of every interface `source` lists that holds `address`, handed to `each` once for
/// each of its entries that holds it; for the unspecified address, every entry's, as a socket bound
/// to it is on every interface, as upstream names it (`commons/zenoh-util/src/net/mod.rs` @
/// `pub fn get_interface_names_by_addr(addr: IpAddr) -> ZResult<Vec<String>> {`). `false` when
/// the entries could not be read, or one that would be named has a name that is not text, which
/// leaves the answer undetermined rather than short of that interface.
#[cfg(unix)]
fn names_of_address_in(source: Source<'_>, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
    let address = address.to_canonical();
    let mut unnamed = false;
    let read = source(&mut |entry: Entry<'_>| {
        if !address.is_unspecified() && entry.address != Some(address) {
            return;
        }
        match core::str::from_utf8(entry.name) {
            Ok(name) => each(name),
            Err(_) => unnamed = true,
        }
    });
    read && !unnamed
}

/// The one walk of the host's interfaces on Linux: every entry `getifaddrs` would list, read from
/// the kernel's routing socket into the walk's own buffer and handed to `visit` in that list's
/// order. `false` when the list could not be read whole.
#[cfg(all(target_os = "linux", feature = "interface-list-no-heap"))]
#[inline(never)]
fn each_interface(visit: &mut dyn FnMut(Entry<'_>)) -> bool {
    netlink::each_entry(visit)
}

/// The one walk of the host's interfaces: every entry of `getifaddrs`' list that names its
/// interface, read where the system holds it and handed to `visit` in the list's order. `false`,
/// `visit` not called, when the list could not be read.
#[cfg(all(
    unix,
    not(all(target_os = "linux", feature = "interface-list-no-heap"))
))]
#[inline(never)]
fn each_interface(visit: &mut dyn FnMut(Entry<'_>)) -> bool {
    let Some(list) = HostList::read() else {
        return false;
    };
    for entry in list.entries() {
        visit(entry);
    }
    true
}

/// The system's list as `getifaddrs` gives it, held until it is dropped, which gives it back: the
/// walk of a build that does not read Linux's routing socket, and the table's reading everywhere.
#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
struct HostList {
    head: *mut libc::ifaddrs,
}

#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
impl HostList {
    /// The host's list now, or `None` when `getifaddrs` could not read it.
    fn read() -> Option<Self> {
        let mut head: *mut libc::ifaddrs = core::ptr::null_mut();
        // SAFETY: `getifaddrs` writes the head of a list it allocates through the out-pointer and
        // returns 0 on success; on failure `head` is not read.
        if unsafe { libc::getifaddrs(&mut head) } != 0 {
            return None;
        }
        Some(Self { head })
    }

    /// Every entry of the list that names its interface, in the list's order.
    fn entries(&self) -> HostEntries<'_> {
        HostEntries {
            at: self.head,
            _list: core::marker::PhantomData,
        }
    }
}

#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
impl Drop for HostList {
    fn drop(&mut self) {
        // SAFETY: `head` is the list a successful `getifaddrs` returned, given back once; no
        // entry borrowed from it outlives the borrow of `self` it was read under.
        unsafe { libc::freeifaddrs(self.head) };
    }
}

/// A walk of a [`HostList`]'s entries.
#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
#[derive(Clone)]
struct HostEntries<'a> {
    at: *mut libc::ifaddrs,
    _list: core::marker::PhantomData<&'a HostList>,
}

#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
impl<'a> Iterator for HostEntries<'a> {
    type Item = Entry<'a>;

    fn next(&mut self) -> Option<Entry<'a>> {
        while !self.at.is_null() {
            // SAFETY: `at` is a node of the list the walk borrows, live until the list is dropped,
            // and the list is not changed while it is walked.
            let ifa = unsafe { &*self.at };
            self.at = ifa.ifa_next;
            if ifa.ifa_name.is_null() {
                continue;
            }
            let flags = ifa.ifa_flags as libc::c_int;
            return Some(Entry {
                // SAFETY: a non-null `ifa_name` is the interface's NUL-terminated name, owned by
                // the list the walk borrows.
                name: unsafe { core::ffi::CStr::from_ptr(ifa.ifa_name) }.to_bytes(),
                index: None,
                up: flags & libc::IFF_UP != 0,
                running: flags & libc::IFF_RUNNING != 0,
                multicast: flags & libc::IFF_MULTICAST != 0,
                #[cfg(feature = "host-multicast")]
                loopback: flags & libc::IFF_LOOPBACK != 0,
                address: sockaddr_ip(ifa.ifa_addr),
            });
        }
        None
    }
}

/// The host's interfaces as the table lists them, in the table's order.
#[cfg(all(unix, feature = "host-multicast"))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterfaceTable {
    rows: Vec<InterfaceRow>,
}

#[cfg(all(unix, feature = "host-multicast"))]
impl InterfaceTable {
    /// A table of `rows`, in the order given.
    pub fn from_rows(rows: Vec<InterfaceRow>) -> Self {
        Self { rows }
    }

    /// The host's table now, or `None` when `getifaddrs` could not read it.
    pub fn read() -> Option<Self> {
        let list = HostList::read()?;
        let mut rows: Vec<InterfaceRow> = Vec::new();
        for entry in list.entries() {
            let name = String::from_utf8_lossy(entry.name).into_owned();
            // The table lists an interface once for each address it holds: its index is asked of
            // the system once.
            let index = match rows.iter().find(|row| row.name == name) {
                Some(row) => row.index,
                None => index_of_name_bytes(entry.name),
            };
            rows.push(InterfaceRow {
                name,
                index,
                up: entry.up,
                running: entry.running,
                multicast: entry.multicast,
                loopback: entry.loopback,
                address: entry.address,
            });
        }
        Some(Self { rows })
    }

    /// Hand `visit` every row as an entry of the host's list reads, in the table's order: the walk's
    /// input where a test states the host's interfaces.
    fn each(&self, visit: &mut dyn FnMut(Entry<'_>)) -> bool {
        for row in &self.rows {
            visit(row.entry());
        }
        true
    }

    /// The first address of the family `v6` names of every interface that can carry multicast, one
    /// for each interface, in the table's order, folded into `out`: the interfaces a scouting window
    /// asks a group of that family on under [`InterfaceRule::CarriesMulticast`], as zenoh's `auto`
    /// asks (`commons/zenoh-util/src/net/mod.rs` @
    /// `if iface.is_up() && iface.is_running() && iface.is_multicast() {`). A second socket on the
    /// same interface would reach no node the first does not, and a loopback has no `IFF_MULTICAST`
    /// on the hosts this crate is built for, so the flag test leaves it out.
    pub fn multicast_interface_addresses(&self, v6: bool, out: &mut [MulticastInterface]) -> Kept {
        self.interface_addresses(InterfaceRule::CarriesMulticast, v6, out)
    }

    /// The first address of the family `v6` names of every interface `rule` takes, one for each
    /// interface, in the table's order, folded into `out` (see [`InterfaceRule`]).
    pub fn interface_addresses(
        &self,
        rule: InterfaceRule,
        v6: bool,
        out: &mut [MulticastInterface],
    ) -> Kept {
        interfaces_in(
            &|visit: &mut dyn FnMut(Entry<'_>)| self.each(visit),
            rule.asked(),
            v6,
            out,
        )
        .unwrap_or_default()
    }

    /// The interface an unpinned multicast link of the family `v6` names joins and sends on: the
    /// first unicast address of that family, not a loopback's, of an interface that can carry
    /// multicast, in the table's order, with the interface's index; `None` when no interface holds
    /// one. Upstream's link takes the same address, the first that suits it of
    /// `get_unicast_addresses_of_multicast_interfaces`, and joins and sends on its interface.
    pub fn link_interface(&self, v6: bool) -> Option<MulticastInterface> {
        first_interface_in(
            &|visit: &mut dyn FnMut(Entry<'_>)| self.each(visit),
            Asked::Routable,
            v6,
        )
        .ok()
        .flatten()
    }

    /// Hand `name` the name of the first interface that is fit for a group of the family `v6` names,
    /// in the table's order: `IFF_MULTICAST` and no loopback, and one that [`Self::interface_named`]
    /// answers with an address by its name, so up and with a carrier. It is the one a group whose
    /// `#iface=` is `word` is joined on. `name` is not called where there is none, nor where an
    /// interface is called `word`.
    pub fn name_group_interface(&self, word: &str, v6: bool, name: &mut dyn FnMut(&str)) {
        name_group_interface_in(
            &|visit: &mut dyn FnMut(Entry<'_>)| self.each(visit),
            word,
            v6,
            name,
        );
    }

    /// The interface named `name` by its first unicast address of the family `v6` names, in the
    /// table's order, with its index, or why there is none to give: an interface that is absent,
    /// down or without a carrier is refused in that order, as upstream refuses it; one that is up
    /// and running and holds no such address is `None`, which the caller judges.
    pub fn interface_named(
        &self,
        name: &str,
        v6: bool,
    ) -> Result<Option<MulticastInterface>, IfaceResolveError> {
        first_interface_in(
            &|visit: &mut dyn FnMut(Entry<'_>)| self.each(visit),
            Asked::Named(name.as_bytes()),
            v6,
        )
    }

    /// The index of every interface that holds `address`, once each and in the table's order,
    /// folded into `out`. An address may sit on several interfaces (a link-local one does), so
    /// every carrier is given and the caller says what several mean. An IPv4 address an IPv6
    /// socket reports in its mapped form is the IPv4 address; the unspecified address is held by no
    /// interface.
    pub fn indices_of_address(&self, address: IpAddr, out: &mut [u32]) -> Kept {
        indices_of_address_in(
            &|visit: &mut dyn FnMut(Entry<'_>)| self.each(visit),
            address,
            out,
        )
        .unwrap_or_default()
    }

    /// The name of every interface that holds `address`, handed to `each` once for each row that
    /// holds it, in the table's order; for the unspecified address every row's, as a socket bound
    /// to it is on every interface. An IPv4 address an IPv6 socket reports in its mapped form is
    /// the IPv4 address. `false` when a row that would be named has a name that is not text.
    pub fn names_of_address(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        names_of_address_in(
            &|visit: &mut dyn FnMut(Entry<'_>)| self.each(visit),
            address,
            each,
        )
    }
}

/// The IP address a `sockaddr` of the table carries, or `None` for a null pointer or a family
/// other than the two (the link-layer entries the table also lists).
#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
fn sockaddr_ip(sa: *const libc::sockaddr) -> Option<IpAddr> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: `sa` is non-null and points at a socket address the list owns; the family is the
    // first field of every form, and the read is unaligned because the list may pack a wider form
    // behind a pointer typed as the narrow one.
    let family = c_int_of(unsafe { core::ptr::read_unaligned(sa) }.sa_family);
    match family {
        libc::AF_INET => {
            // SAFETY: the family says the address is a `sockaddr_in`.
            let v4 = unsafe { core::ptr::read_unaligned(sa.cast::<libc::sockaddr_in>()) };
            Some(IpAddr::from(v4.sin_addr.s_addr.to_ne_bytes()))
        }
        libc::AF_INET6 => {
            // SAFETY: the family says the address is a `sockaddr_in6`.
            let v6 = unsafe { core::ptr::read_unaligned(sa.cast::<libc::sockaddr_in6>()) };
            Some(IpAddr::from(v6.sin6_addr.s6_addr))
        }
        _ => None,
    }
}

/// The family field of a socket address as the kernel's family numbers are typed.
#[cfg(all(
    unix,
    any(
        not(all(target_os = "linux", feature = "interface-list-no-heap")),
        feature = "host-multicast"
    )
))]
fn c_int_of(family: libc::sa_family_t) -> libc::c_int {
    libc::c_int::from(family)
}

/// Which interfaces a scouting window walks of the host's when no interface is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceRule {
    /// Every interface that is up, running and `IFF_MULTICAST`, as zenoh's `auto` takes them
    /// (`commons/zenoh-util/src/net/mod.rs` @
    /// `if iface.is_up() && iface.is_running() && iface.is_multicast() {`).
    CarriesMulticast,
    /// Every interface that is up, a loopback and one with no carrier among them, as zenoh-pico's
    /// scout iterator takes them, which asks of an entry its family and `IFF_UP` alone
    /// (`vendor/zenoh-pico/src/link/transport/udp/udp_posix.c` @
    /// `((iter->_current->ifa_flags & IFF_UP) == 0U) ||`).
    Up,
}

impl InterfaceRule {
    /// The rule a window walks by: [`Self::CarriesMulticast`] where `carriers` (the session's
    /// `scout-multicast-interfaces` policy), [`Self::Up`] otherwise.
    pub const fn of(carriers: bool) -> Self {
        if carriers {
            Self::CarriesMulticast
        } else {
            Self::Up
        }
    }

    /// The walk's question for the rule.
    #[cfg(unix)]
    const fn asked(self) -> Asked<'static> {
        match self {
            Self::CarriesMulticast => Asked::Multicast,
            Self::Up => Asked::Up,
        }
    }
}

/// The first address of the family `v6` names of every interface that can carry multicast, read
/// from the host's list now and folded into `out`; `None` when it could not be read. See
/// `InterfaceTable::multicast_interface_addresses`.
#[cfg(unix)]
pub fn multicast_interface_addresses(v6: bool, out: &mut [MulticastInterface]) -> Option<Kept> {
    interface_addresses(InterfaceRule::CarriesMulticast, v6, out)
}

/// The first address of the family `v6` names of every interface `rule` takes, read from the
/// host's list now and folded into `out`; `None` when it could not be read. See
/// `InterfaceTable::interface_addresses`.
#[cfg(unix)]
pub fn interface_addresses(
    rule: InterfaceRule,
    v6: bool,
    out: &mut [MulticastInterface],
) -> Option<Kept> {
    interfaces_in(&each_interface, rule.asked(), v6, out).ok()
}

/// The interfaces a walk hands a scouting window: one past the most it asks on, so that a window
/// handed more than it takes still says it left interfaces out.
#[cfg(unix)]
const WALKED: usize = wz_session_core::caps::MAX_SCOUT_INTERFACES + 1;

/// Hand `each` every interface that can carry multicast and holds an address of the family `v6`
/// names, with its first one ([`walk_interfaces`] under [`InterfaceRule::CarriesMulticast`]).
#[cfg(unix)]
pub fn walk_multicast_interfaces(v6: bool, each: &mut dyn FnMut(MulticastInterface)) -> bool {
    walk_interfaces(InterfaceRule::CarriesMulticast, v6, each)
}

/// Hand `each` every interface `rule` takes that holds an address of the family `v6` names, with
/// its first one, read from the host's list now where the system holds it
/// ([`interface_addresses`], into a buffer of the stack): whether the list could be read, `each`
/// not called where it could not. Nothing of the list is copied and no list of addresses made: a
/// scouting window asks its interfaces with no allocation of its own.
#[cfg(unix)]
pub fn walk_interfaces(
    rule: InterfaceRule,
    v6: bool,
    each: &mut dyn FnMut(MulticastInterface),
) -> bool {
    let mut held = [MulticastInterface::EMPTY; WALKED];
    let Some(kept) = interface_addresses(rule, v6, &mut held) else {
        return false;
    };
    for &interface in held.iter().take(kept.len) {
        each(interface);
    }
    true
}

/// The system's index of the interface whose name is `name`, 0 for none: a name with a NUL in
/// it, at which the system would read a shorter name, or longer than an interface's name can be,
/// is none. The name is copied with its terminator into a buffer of the stack, so no text of it is
/// made on the heap. Out of line: every question of the walk that names an interface reads by it.
#[cfg(unix)]
#[inline(never)]
fn index_of_name_bytes(name: &[u8]) -> u32 {
    if name.len() >= libc::IF_NAMESIZE || name.contains(&0) {
        return 0;
    }
    let mut text = [0u8; libc::IF_NAMESIZE];
    let Some(into) = text.get_mut(..name.len()) else {
        return 0;
    };
    into.copy_from_slice(name);
    // SAFETY: `text` holds `name` and a NUL after it, and lives for the call, which only reads it.
    unsafe { libc::if_nametoindex(text.as_ptr().cast()) }
}

/// The interface an unpinned multicast link of the family `v6` names joins and sends on, read from
/// the host's list now where the system holds it; `Ok(None)` when no interface holds such an
/// address. See `InterfaceTable::link_interface`.
#[cfg(unix)]
pub fn link_interface(v6: bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
    first_interface_in(&each_interface, Asked::Routable, v6)
}

/// The interface named `name`, by its first unicast address of the family `v6` names and with its
/// index, read from the host's list now where the system holds it. See
/// `InterfaceTable::interface_named`.
#[cfg(unix)]
pub fn interface_named(
    name: &str,
    v6: bool,
) -> Result<Option<MulticastInterface>, IfaceResolveError> {
    first_interface_in(&each_interface, Asked::Named(name.as_bytes()), v6)
}

/// Hand `name` the name of the interface a group of the family `v6` names is joined on whose
/// `#iface=` is `word`, a word that leaves it to the host, read from the host's list now. See
/// `InterfaceTable::name_group_interface`.
#[cfg(all(unix, feature = "host-multicast"))]
pub fn name_group_interface(word: &str, v6: bool, name: &mut dyn FnMut(&str)) {
    name_group_interface_in(&each_interface, word, v6, name);
}

wz_runtime_coop::with_heap_link_seams! {
/// How the interface a group's link was laid on was found, and the address of it the link sends
/// from, which is asked of it again.
#[cfg(feature = "host-multicast")]
#[derive(Debug, Clone, Copy)]
pub(crate) enum LaidOn<'n> {
    /// By its name, and the address where the link sends from the interface's own.
    Name(&'n str, Option<IpAddr>),
    /// By an address it holds.
    Address(IpAddr),
    /// As the one the host names for a link that names none ([`link_interface`]).
    Choice(IpAddr),
}

/// What became of the interface a group's link was laid on.
#[cfg(feature = "host-multicast")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It is there, as the link was laid.
    Here,
    /// It is gone, down or without an address, and so is any the link could be laid on in its
    /// place.
    Away,
    /// The link laid again would stand on another interface, or send from another address.
    Moved,
    /// It is there as the link was laid, and was gone meanwhile or may have been: its address was
    /// given again, so what the system took with the interface is to be asked for again.
    #[cfg(any(windows, test))]
    Returned,
}

/// An address of an interface as Windows gave it, which one given again is told from: neither the
/// address nor the interface's index says it, as an adapter set down and up again may have both, and
/// the memberships taken before went with it. Its interface is told by
/// its LUID, which stays an adapter's own where the index may change.
#[cfg(any(windows, all(test, feature = "host-multicast")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GivenAddress {
    address: IpAddr,
    /// The interface's `NET_LUID`.
    interface: u64,
    /// When the address was given (`CreationTimeStamp`).
    given_at: i64,
    /// Whether it was found gone, or its interface without a network, since.
    was_gone: bool,
}

/// What Windows says of a [`GivenAddress`] now.
#[cfg(any(windows, all(test, feature = "host-multicast")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AddressNow {
    /// Its interface holds it and has a network: when it was given, and the index its interface has.
    Held { at: i64, index: u32 },
    /// Its interface holds it and has no network, or may not use it yet.
    Down,
    /// Its interface holds it no more, or is no more.
    Gone,
    /// The system did not say.
    Unread,
}

#[cfg(any(windows, all(test, feature = "host-multicast")))]
impl GivenAddress {
    /// The address `address` given to the interface `interface` at `given_at`, for a test to state.
    #[cfg(test)]
    pub(crate) const fn stated(address: IpAddr, interface: u64, given_at: i64) -> Self {
        Self {
            address,
            interface,
            given_at,
            was_gone: false,
        }
    }

    /// The address itself.
    pub(crate) const fn address(&self) -> IpAddr {
        self.address
    }

    /// What became of the interface a link was laid on by this address, of which the system says
    /// `now`; `list` is what its table of adapters says, read only where the address is gone, as
    /// only the table tells what the link's name stands for since. One given again and one that was
    /// gone are held as given now, and told returned once.
    pub(crate) fn stands(&mut self, now: AddressNow, list: impl FnOnce() -> Standing) -> Standing {
        match now {
            AddressNow::Unread => Standing::Here,
            AddressNow::Held { at, .. } if at == self.given_at && !self.was_gone => Standing::Here,
            AddressNow::Held { at, .. } => {
                self.given_at = at;
                self.was_gone = false;
                Standing::Returned
            }
            AddressNow::Down => {
                self.was_gone = true;
                Standing::Away
            }
            AddressNow::Gone => {
                self.was_gone = true;
                match list() {
                    Standing::Here => Standing::Moved,
                    told => told,
                }
            }
        }
    }
}

/// The address `address` as the interface of index `index` holds it now; `None` where it holds none
/// that a link may be laid on, or the system does not say.
#[cfg(all(windows, feature = "host-multicast"))]
pub(crate) fn given_address(address: IpAddr, index: u32) -> Option<GivenAddress> {
    if index == 0 {
        return None;
    }
    let row = address_row(address, 0, index).ok()?;
    // SAFETY: both readings of the LUID are its one 64-bit value.
    let interface = unsafe { row.InterfaceLuid.Value };
    let given = GivenAddress {
        address,
        interface,
        given_at: row.CreationTimeStamp,
        was_gone: false,
    };
    matches!(address_now(&given), AddressNow::Held { .. }).then_some(given)
}

/// What the system says of `given` now, asked of its own row and its interface's, each filled where
/// it lies on this frame: no table is made, and nothing is allocated here.
#[cfg(all(windows, feature = "host-multicast"))]
pub(crate) fn address_now(given: &GivenAddress) -> AddressNow {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetIpInterfaceEntry, MIB_IPINTERFACE_ROW,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
    use windows_sys::Win32::Networking::WinSock::{
        IpDadStateDeprecated, IpDadStatePreferred, AF_INET, AF_INET6,
    };
    let refused = |code| match code {
        ERROR_FILE_NOT_FOUND | ERROR_NOT_FOUND => AddressNow::Gone,
        _ => AddressNow::Unread,
    };
    let row = match address_row(given.address, given.interface, 0) {
        Ok(row) => row,
        Err(code) => return refused(code),
    };
    if row.DadState != IpDadStatePreferred && row.DadState != IpDadStateDeprecated {
        return AddressNow::Down;
    }
    let mut interface = MIB_IPINTERFACE_ROW {
        Family: if given.address.is_ipv6() {
            AF_INET6
        } else {
            AF_INET
        },
        InterfaceLuid: NET_LUID_LH {
            Value: given.interface,
        },
        ..Default::default()
    };
    // SAFETY: the row is this frame's, its family and LUID set as the call asks, and is written for
    // the call alone.
    match unsafe { GetIpInterfaceEntry(&mut interface) } {
        NO_ERROR if interface.Connected => AddressNow::Held {
            at: row.CreationTimeStamp,
            index: row.InterfaceIndex,
        },
        NO_ERROR => AddressNow::Down,
        code => refused(code),
    }
}

/// The system's row of the unicast address `address` of the interface of the LUID `luid`, or of the
/// index `index` where the LUID is 0 (`GetUnicastIpAddressEntry`), or the code it refused with.
#[cfg(all(windows, feature = "host-multicast"))]
fn address_row(
    address: IpAddr,
    luid: u64,
    index: u32,
) -> Result<windows_sys::Win32::NetworkManagement::IpHelper::MIB_UNICASTIPADDRESS_ROW, u32> {
    use windows_sys::Win32::Foundation::NO_ERROR;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetUnicastIpAddressEntry, MIB_UNICASTIPADDRESS_ROW,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, IN6_ADDR, IN6_ADDR_0, IN_ADDR, IN_ADDR_0, SOCKADDR_IN, SOCKADDR_IN6,
        SOCKADDR_INET,
    };
    let address = match address {
        IpAddr::V4(address) => SOCKADDR_INET {
            Ipv4: SOCKADDR_IN {
                sin_family: AF_INET,
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 {
                        S_addr: u32::from_ne_bytes(address.octets()),
                    },
                },
                ..Default::default()
            },
        },
        IpAddr::V6(address) => SOCKADDR_INET {
            Ipv6: SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 {
                        Byte: address.octets(),
                    },
                },
                ..Default::default()
            },
        },
    };
    let mut row = MIB_UNICASTIPADDRESS_ROW {
        Address: address,
        InterfaceLuid: NET_LUID_LH { Value: luid },
        InterfaceIndex: index,
        ..Default::default()
    };
    // SAFETY: the row is this frame's, its address and interface set as the call asks, and is
    // written for the call alone.
    match unsafe { GetUnicastIpAddressEntry(&mut row) } {
        NO_ERROR => Ok(row),
        code => Err(code),
    }
}

/// What became of the interface of index `index` that a link of the family `v6` names was laid on as
/// `laid` says. On Linux an interface that stands is asked in a few calls that take no memory and
/// wait for nothing, and the host's list is read only where it does not.
#[cfg(feature = "host-multicast")]
pub(crate) fn standing(index: u32, laid: LaidOn<'_>, v6: bool) -> Standing {
    #[cfg(target_os = "linux")]
    {
        let (name, own) = match laid {
            LaidOn::Name(name, own) => (Some(name.as_bytes()), own),
            LaidOn::Address(own) | LaidOn::Choice(own) => (None, Some(own)),
        };
        if name.is_none_or(|name| index_of_name_bytes(name) == index)
            && asked::stands(index, name, own)
        {
            return Standing::Here;
        }
    }
    let listed = listed_standing(
        index,
        laid,
        |name| interface_named(name, v6),
        || link_interface(v6),
        interface_indices_of_address,
    );
    // The list's holders of an address say nothing of whether they are up, which was asked above.
    if cfg!(target_os = "linux") && listed == Standing::Here && matches!(laid, LaidOn::Address(_)) {
        return Standing::Away;
    }
    listed
}

/// The length of the prefix of `own` on the interface of index `index`: `None` of an IPv6 address,
/// on a host whose links read none, and where the host does not say.
#[cfg(feature = "host-multicast")]
pub(crate) fn prefix(index: u32, own: IpAddr) -> Option<u8> {
    #[cfg(target_os = "linux")]
    if let IpAddr::V4(own) = own {
        return asked::prefix_v4(index, own);
    }
    let _ = (index, own);
    None
}

/// [`standing`] as the host's list tells it: `named` answers what a link laid by a name would stand
/// on, `chosen` one that names no interface, and `holders` who holds an address. An answer that
/// could not be read says nothing changed. Apart from the host, so that each case is told without
/// interfaces of its own.
#[cfg(feature = "host-multicast")]
fn listed_standing(
    index: u32,
    laid: LaidOn<'_>,
    named: impl FnOnce(&str) -> Result<Option<MulticastInterface>, IfaceResolveError>,
    chosen: impl FnOnce() -> Result<Option<MulticastInterface>, IfaceResolveError>,
    holders: impl FnOnce(IpAddr, &mut [u32]) -> Result<Kept, IfaceResolveError>,
) -> Standing {
    let (there, own) = match laid {
        LaidOn::Name(name, own) => (named(name), own),
        LaidOn::Choice(own) => (chosen(), Some(own)),
        LaidOn::Address(own) => {
            let mut held = [0u32; 8];
            return match holders(own, &mut held) {
                Ok(Kept { len: 0, .. }) => Standing::Away,
                Ok(kept) if !held.iter().take(kept.len).any(|at| *at == index) => Standing::Moved,
                Ok(_) | Err(_) => Standing::Here,
            };
        }
    };
    match there {
        Ok(Some(there)) if there.index != index || own.is_some_and(|own| own != there.address) => {
            Standing::Moved
        }
        Ok(Some(_)) | Err(IfaceResolveError::Undetermined) => Standing::Here,
        Ok(None) | Err(_) => Standing::Away,
    }
}
}

/// The index of every interface that holds `address`, read from the host's list now where the
/// system holds it, each asked of the system by its name, and folded into `out`. See
/// `InterfaceTable::indices_of_address`.
#[cfg(unix)]
pub fn interface_indices_of_address(
    address: IpAddr,
    out: &mut [u32],
) -> Result<Kept, IfaceResolveError> {
    indices_of_address_in(&each_interface, address, out).ok_or(IfaceResolveError::Undetermined)
}

/// The names of the interfaces that hold `address`, read from the host's list now where the
/// system holds it and handed to `each`: what a socket of this host answers of the NICs its end
/// sits on (`StreamSocket::interfaces_of`, `DatagramSocket::interfaces_of`), with the rule of
/// `InterfaceTable::names_of_address`. `false` when the list could not be read.
#[cfg(unix)]
pub fn interface_names_of_address(address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
    names_of_address_in(&each_interface, address, each)
}

/// Windows lists no interface by flags here: a scouting window asks by the group family's
/// wildcard, its egress the system's choice, as zenoh-pico's scout asks there with no interface
/// iterator.
#[cfg(windows)]
pub fn multicast_interface_addresses(v6: bool, out: &mut [MulticastInterface]) -> Option<Kept> {
    let _ = (v6, out);
    None
}

/// See the Windows form of [`multicast_interface_addresses`]: there is no list to walk, and
/// `each` is not called.
#[cfg(windows)]
pub fn walk_multicast_interfaces(v6: bool, each: &mut dyn FnMut(MulticastInterface)) -> bool {
    let _ = (v6, each);
    false
}

/// See the Windows form of [`multicast_interface_addresses`]: there is no list to walk under any
/// rule, and `each` is not called.
#[cfg(windows)]
pub fn walk_interfaces(
    rule: InterfaceRule,
    v6: bool,
    each: &mut dyn FnMut(MulticastInterface),
) -> bool {
    let _ = (rule, v6, each);
    false
}

/// See the Windows form of [`multicast_interface_addresses`]: an unpinned link stays on the
/// system's choice of interface.
#[cfg(windows)]
pub fn link_interface(v6: bool) -> Result<Option<MulticastInterface>, IfaceResolveError> {
    let _ = v6;
    Err(IfaceResolveError::Undetermined)
}

/// The adapter named `name` (its `AdapterName`, its `FriendlyName` or its `Description`, the names
/// upstream reads an adapter by), by its first unicast address of the family `v6` names, with the
/// index the family has there, read from the adapter table now in one walk of it: an IPv6 group is
/// joined on it, and an IPv4 one by the address. `Ok(None)` for an adapter that holds no address of the
/// family. A name no adapter answers to, and one whose adapters are all down, are refused as on a
/// POSIX host, where upstream joins by whatever address the table holds
/// (`commons/zenoh-util/src/net/mod.rs` @
/// `pub fn get_interface(name: &str) -> ZResult<Option<IpAddr>> {`): a group joined on an adapter
/// that is down hears nothing and says nothing.
#[cfg(windows)]
pub fn interface_named(
    name: &str,
    v6: bool,
) -> Result<Option<MulticastInterface>, IfaceResolveError> {
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
    let mut first = None;
    let mut seen = Seen::default();
    let read = ask_adapters(
        u32::from(AF_UNSPEC),
        &mut AdapterQuestion::FirstOfName {
            name,
            v6,
            first: &mut first,
            seen: &mut seen,
        },
    );
    if !read {
        return Err(IfaceResolveError::Undetermined);
    }
    seen.usable()?;
    Ok(first)
}

/// Hand `name` the `AdapterName` of the adapter a group of the family `v6` names is joined on whose
/// `#iface=` is `word`, a word that leaves it to the host, read from the adapter table now
/// ([`name_group_adapter_in`]).
#[cfg(all(windows, feature = "host-multicast"))]
pub fn name_group_interface(word: &str, v6: bool, name: &mut dyn FnMut(&str)) {
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
    let ask = |question: &mut AdapterQuestion<'_, '_>| ask_adapters(u32::from(AF_UNSPEC), question);
    name_group_adapter_in(&ask, word, v6, name);
}

/// Hand `name` the `AdapterName` of the first adapter of the table `ask` asks that carries a group
/// of the family `v6` names: one that carries multicast and is no loopback, whose join by its name
/// is not refused ([`Seen::joins_by_name`]). The `AdapterName`, as it is the one name of an adapter that nothing renames and
/// no other has. `name` is called once at the most, and not where an adapter answers to `word`,
/// which is the one a group that writes the word names, nor where the table could not be read.
#[cfg(all(any(windows, test), feature = "host-multicast"))]
fn name_group_adapter_in(
    ask: &dyn Fn(&mut AdapterQuestion<'_, '_>) -> bool,
    word: &str,
    v6: bool,
    name: &mut dyn FnMut(&str),
) {
    let mut first = None;
    let mut seen = Seen::default();
    let read = ask(&mut AdapterQuestion::FirstOfName {
        name: word,
        v6,
        first: &mut first,
        seen: &mut seen,
    });
    if read && !seen.found {
        ask(&mut AdapterQuestion::FirstForGroups {
            v6,
            named: &mut false,
            name,
        });
    }
}

/// The `Ipv6IfIndex` of every adapter that holds `address`, the index upstream's
/// `get_index_of_interface` gives for an address of either family, read from the adapter table and
/// folded into `out`; a table that cannot be read is undetermined, not "no carrier". The table of
/// both families, where upstream reads the IPv4 one alone, which lists no IPv6 address, so that an
/// `#iface=` that is one would name an address no adapter holds. Out of line: the open of a group
/// asks it at each place it names an interface by an address.
#[cfg(windows)]
#[inline(never)]
pub fn interface_indices_of_address(
    address: IpAddr,
    out: &mut [u32],
) -> Result<Kept, IfaceResolveError> {
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
    let mut fold = Fold::new(out);
    let read = ask_adapters(
        u32::from(AF_UNSPEC),
        &mut AdapterQuestion::IndicesOf {
            address: address.to_canonical(),
            out: &mut fold,
        },
    );
    if !read {
        return Err(IfaceResolveError::Undetermined);
    }
    Ok(fold.kept)
}

/// The adapters that hold `address`, by `AdapterName`, handed to `each`; a table that cannot be read
/// is undetermined, not "on no adapter".
///
/// A specified address is looked up in the system's table of unicast addresses
/// (`GetUnicastIpAddressTable`), which the system allocates and is given back (`FreeMibTable`), as
/// `getifaddrs`' list is on a POSIX host, and each adapter that holds it is named by its interface
/// identifier written as `AdapterName` writes it ([`guid_text`]): a link made after a session
/// opens asks this, and the session takes nothing from the heap after its open. The unspecified
/// address names every adapter of the adapter table, as upstream names them
/// (`AdapterQuestion::NamesOf`), and leaves the answer undetermined where an adapter's name is not
/// text; the system's interface table answers it without a buffer of ours once the rule that picks
/// its adapters is settled (`ADAPTER_RULES`).
#[cfg(windows)]
pub fn interface_names_of_address(address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
    let address = address.to_canonical();
    if !address.is_unspecified() {
        return unicast_table_names(address, each);
    }
    let mut unnamed = false;
    let read = ask_adapters(
        u32::from(AF_UNSPEC),
        &mut AdapterQuestion::NamesOf {
            address,
            each,
            unnamed: &mut unnamed,
        },
    );
    read && !unnamed
}

/// A table the system allocated for a call of its interface helper, given back when dropped.
#[cfg(windows)]
struct MibTable<T>(*mut T);

#[cfg(windows)]
impl<T> Drop for MibTable<T> {
    fn drop(&mut self) {
        // SAFETY: the table a successful `Get...Table` call returned, given back once.
        unsafe { windows_sys::Win32::NetworkManagement::IpHelper::FreeMibTable(self.0.cast()) };
    }
}

/// The `AdapterName` of each adapter that holds `address`, a specified canonical address, in the
/// order of the system's table of unicast addresses; `false` when the table could not be read or an
/// adapter's identifier could not be written.
#[cfg(windows)]
fn unicast_table_names(address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ConvertInterfaceLuidToGuid, GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_ROW,
        MIB_UNICASTIPADDRESS_TABLE,
    };
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

    let mut head: *mut MIB_UNICASTIPADDRESS_TABLE = core::ptr::null_mut();
    // SAFETY: the call writes the head of a table it allocates through the out-pointer and returns
    // 0 on success; on failure `head` is not read.
    if unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut head) } != 0 || head.is_null() {
        return false;
    }
    let table = MibTable(head);
    // SAFETY: a successful call's table holds `NumEntries` rows from `Table`, live until it is
    // given back, which `table` does after the walk.
    let rows: &[MIB_UNICASTIPADDRESS_ROW] = unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!((*table.0).Table).cast(),
            (*table.0).NumEntries as usize,
        )
    };
    for row in rows {
        let held = windows_sockaddr_ip(core::ptr::from_ref(&row.Address).cast());
        if held.map(|held| held.to_canonical()) != Some(address) {
            continue;
        }
        let mut guid = windows_sys::core::GUID {
            data1: 0,
            data2: 0,
            data3: 0,
            data4: [0; 8],
        };
        // SAFETY: both point at whole values live for the call, the one read and the other written.
        if unsafe { ConvertInterfaceLuidToGuid(&row.InterfaceLuid, &mut guid) } != 0 {
            return false;
        }
        let text = guid_text(guid.data1, guid.data2, guid.data3, guid.data4);
        let Ok(name) = core::str::from_utf8(&text) else {
            return false;
        };
        each(name);
    }
    true
}

/// An interface identifier written as `AdapterName` writes it: the GUID in braces, its hex digits
/// upper case, `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
#[cfg(any(windows, test))]
fn guid_text(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> [u8; 38] {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut bytes = [0u8; 16];
    bytes[..4].copy_from_slice(&data1.to_be_bytes());
    bytes[4..6].copy_from_slice(&data2.to_be_bytes());
    bytes[6..8].copy_from_slice(&data3.to_be_bytes());
    bytes[8..].copy_from_slice(&data4);
    let mut text = [b'-'; 38];
    text[0] = b'{';
    text[37] = b'}';
    let mut at = 1;
    for (place, byte) in bytes.iter().enumerate() {
        // A dash stands before the bytes of each group after the first: 4, 2, 2, 2 and 6 bytes.
        if matches!(place, 4 | 6 | 8 | 10) {
            at += 1;
        }
        text[at] = DIGITS[usize::from(byte >> 4)];
        text[at + 1] = DIGITS[usize::from(byte & 0xF)];
        at += 2;
    }
    text
}

/// One rule of which rows of the system's interface table (`GetIfTable2`) are the adapters of the
/// adapter table (`GetAdaptersAddresses`): the row's `InterfaceAndOperStatusFlags` bit `bit`, the
/// flag `flag`, must read `keeps`.
#[cfg(all(windows, test))]
struct AdapterRule {
    flag: &'static str,
    bit: u8,
    keeps: bool,
    /// Whether a host's comparison read the rule green
    /// (`the_interface_table_names_the_adapters_the_adapter_table_lists`); upstream states none.
    settled: bool,
}

/// Which interfaces the unspecified address names. Upstream names every adapter the adapter table
/// lists for both families, with no rule of its own (`commons/zenoh-util/src/net/mod.rs` @
/// `pub fn get_interface_names_by_addr(addr: IpAddr) -> ZResult<Vec<String>> {`), and zenoh-pico
/// reads no adapter list on Windows. Which rows of the system's interface table are those adapters
/// is not upstream's to say: the rows below are candidates, and the interface table answers the
/// unspecified address only once a host's comparison settles every row.
#[cfg(all(windows, test))]
const ADAPTER_RULES: &[AdapterRule] = &[AdapterRule {
    flag: "FilterInterface",
    bit: 1,
    keeps: false,
    settled: false,
}];

/// One adapter of the Windows adapter table, read where the table holds it, as far as a multicast
/// socket asks of it: its names are the table's own units, compared where they lie and never
/// copied into text of ours.
#[cfg(any(windows, all(test, feature = "host-multicast")))]
struct Adapter<'a> {
    /// `Ipv6IfIndex`, which is the index upstream gives for an IPv4 address too.
    ipv6_if_index: u32,
    /// `IfIndex`, the adapter's index as an IPv4 interface.
    if_index: u32,
    /// Whether `OperStatus` says the adapter can pass packets, which an adapter that is disabled
    /// or has no carrier does not.
    up: bool,
    /// Whether a group is carried by it: it is no loopback and does not say it carries no multicast.
    #[cfg(feature = "host-multicast")]
    carries_groups: bool,
    /// Every unicast address of the adapter, in the table's order.
    unicast: &'a [IpAddr],
    /// `AdapterName`, the bytes before its NUL.
    adapter_name: &'a [u8],
    /// `FriendlyName`, the UTF-16 units before its NUL.
    friendly_name: &'a [u16],
    /// `Description`, the UTF-16 units before its NUL.
    description: &'a [u16],
}

#[cfg(any(windows, all(test, feature = "host-multicast")))]
impl Adapter<'_> {
    /// Whether the adapter answers to `name` by any of its names, as zenoh's `get_interface`
    /// reads the table (`commons/zenoh-util/src/net/mod.rs` @
    /// `|| name == ffi::pwstr_to_string(iface.FriendlyName)`): unit by unit, so a name is never
    /// decoded into a buffer to be compared.
    fn answers_to(&self, name: &str) -> bool {
        self.adapter_name == name.as_bytes()
            || self.friendly_name.iter().copied().eq(name.encode_utf16())
            || self.description.iter().copied().eq(name.encode_utf16())
    }

    /// Whether a question of the adapter `name` takes its answer from this one: it answers to the
    /// name and is up. What it is is noted in `seen`, the one status of the table standing for an
    /// interface that is up and one that is running.
    fn usable_as(&self, name: &str, seen: &mut Seen) -> bool {
        if !self.answers_to(name) {
            return false;
        }
        seen.note(self.up, self.up);
        self.up
    }
}

/// A question of the Windows adapter table, asked of each adapter the one walk of the table hands it
/// (`each_adapter`), with the caller's place its answer is kept in.
#[cfg(any(windows, all(test, feature = "host-multicast")))]
enum AdapterQuestion<'q, 'b> {
    /// The `Ipv6IfIndex` of every adapter that holds `address`.
    IndicesOf {
        address: IpAddr,
        out: &'q mut Fold<'b, u32>,
    },
    /// The `AdapterName` of every adapter that holds `address`, a canonical address, or of every
    /// adapter when it is the unspecified one, handed to `each`; `unnamed` notes an adapter that
    /// would be named and whose name is not text.
    NamesOf {
        address: IpAddr,
        each: &'q mut dyn FnMut(&str),
        unnamed: &'q mut bool,
    },
    /// The first unicast address of the family `v6` names of the first adapter that answers to
    /// `name`, is up and holds one, with the family's index of it, and what the walk saw of
    /// the adapters of that name.
    FirstOfName {
        name: &'q str,
        v6: bool,
        first: &'q mut Option<MulticastInterface>,
        seen: &'q mut Seen,
    },
    /// The `AdapterName` of the first adapter that is up, carries groups and holds an address of the
    /// family `v6` names, handed to `name`; `named` notes that it was.
    #[cfg(feature = "host-multicast")]
    FirstForGroups {
        v6: bool,
        named: &'q mut bool,
        name: &'q mut dyn FnMut(&str),
    },
}

#[cfg(any(windows, all(test, feature = "host-multicast")))]
impl AdapterQuestion<'_, '_> {
    /// Ask the question of one adapter, keeping what it answers.
    fn visit(&mut self, adapter: &Adapter<'_>) {
        match self {
            AdapterQuestion::IndicesOf { address, out } => {
                if adapter.unicast.contains(address) {
                    let index = adapter.ipv6_if_index;
                    out.keep(index, |held| *held == index);
                }
            }
            AdapterQuestion::NamesOf {
                address,
                each,
                unnamed,
            } => {
                if !address.is_unspecified() && !adapter.unicast.contains(address) {
                    return;
                }
                match core::str::from_utf8(adapter.adapter_name) {
                    Ok(name) => each(name),
                    Err(_) => **unnamed = true,
                }
            }
            AdapterQuestion::FirstOfName {
                name,
                v6,
                first,
                seen,
            } => {
                // Asked of every adapter, so what is seen is the whole table's.
                if !adapter.usable_as(name, seen) || first.is_some() {
                    return;
                }
                let of_family =
                    |address: &&IpAddr| address.is_ipv6() == *v6 && !address.is_multicast();
                **first =
                    adapter
                        .unicast
                        .iter()
                        .find(of_family)
                        .map(|address| MulticastInterface {
                            index: if *v6 {
                                adapter.ipv6_if_index
                            } else {
                                adapter.if_index
                            },
                            address: *address,
                        });
            }
            #[cfg(feature = "host-multicast")]
            AdapterQuestion::FirstForGroups { v6, named, name } => {
                let joins = |&address: &IpAddr| {
                    let index = adapter.ipv6_if_index;
                    let held = MulticastInterface { index, address };
                    Seen::joins_by_name(adapter.up, adapter.up, held, *v6)
                };
                if **named || !adapter.carries_groups || !adapter.unicast.iter().any(joins) {
                    return;
                }
                if let Ok(text) = core::str::from_utf8(adapter.adapter_name) {
                    **named = true;
                    name(text);
                }
            }
        }
    }
}

/// The one walk of the Windows adapter table every question of it is: the table of one address
/// family, read with `GetAdaptersAddresses`, each adapter handed to `visit` in the table's order,
/// read where the call wrote it. The buffer starts at 8192 bytes and is grown up to three times
/// when the call says it is short, as upstream's reading does; `false`, `visit` not called, on any
/// other failure. Out of line, so a build that asks every question carries one walk.
#[cfg(windows)]
#[inline(never)]
fn each_adapter(family: u32, visit: &mut dyn FnMut(&Adapter<'_>)) -> bool {
    use windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

    const START_BYTES: u32 = 8192;
    const MAX_RETRIES: u32 = 3;

    let mut size = START_BYTES;
    let mut retries = 0;
    // Eight-byte units, so the buffer is aligned for the structures the call writes into it.
    let mut buffer: Vec<u64>;
    loop {
        buffer = alloc::vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: `buffer` is at least `size` bytes and 8-aligned, `size` is the in/out length the
        // call expects, and the flags and the reserved pointer are the documented defaults.
        let ret = unsafe {
            GetAdaptersAddresses(
                family,
                0,
                core::ptr::null(),
                buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut size,
            )
        };
        if ret == 0 {
            break;
        }
        if ret != ERROR_BUFFER_OVERFLOW || retries >= MAX_RETRIES {
            return false;
        }
        retries += 1;
    }

    // One list of addresses for the walk, refilled for each adapter.
    let mut unicast = Vec::new();
    let mut cursor = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !cursor.is_null() {
        // SAFETY: `cursor` is the head of the list the successful call wrote into `buffer`, or a
        // `Next` it linked; every pointer of the list points into `buffer`, which outlives the
        // loop.
        let adapter = unsafe { &*cursor };
        unicast.clear();
        let mut entry = adapter.FirstUnicastAddress;
        while !entry.is_null() {
            // SAFETY: a `Next` of the list described above.
            let address = unsafe { &*entry };
            if let Some(ip) = windows_sockaddr_ip(address.Address.lpSockaddr) {
                unicast.push(ip);
            }
            entry = address.Next;
        }
        // SAFETY: each is null or a NUL-terminated text of the list described above, read while
        // `buffer` lives.
        let (adapter_name, friendly_name, description) = unsafe {
            (
                narrow_units(adapter.AdapterName),
                wide_units(adapter.FriendlyName),
                wide_units(adapter.Description),
            )
        };
        visit(&Adapter {
            ipv6_if_index: adapter.Ipv6IfIndex,
            // SAFETY: the union's two readings are its alignment and the length and index in it.
            if_index: unsafe { adapter.Anonymous1.Anonymous.IfIndex },
            up: adapter.OperStatus == IfOperStatusUp,
            #[cfg(feature = "host-multicast")]
            carries_groups: {
                use windows_sys::Win32::NetworkManagement::IpHelper::{
                    IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_NO_MULTICAST,
                };
                // SAFETY: the union's two readings are the flags as one word and as its bits.
                let flags = unsafe { adapter.Anonymous2.Flags };
                adapter.IfType != IF_TYPE_SOFTWARE_LOOPBACK && flags & IP_ADAPTER_NO_MULTICAST == 0
            },
            unicast: &unicast,
            adapter_name,
            friendly_name,
            description,
        });
        cursor = adapter.Next;
    }
    true
}

/// `question` asked of every adapter of the table of `family` ([`each_adapter`]); `false` when the
/// table could not be read.
#[cfg(windows)]
fn ask_adapters(family: u32, question: &mut AdapterQuestion<'_, '_>) -> bool {
    each_adapter(family, &mut |adapter| question.visit(adapter))
}

/// The bytes before the NUL of a byte string of the adapter table, none for a null pointer.
///
/// # Safety
/// `text` is null or points at a NUL-terminated string that lives for `'a`.
#[cfg(windows)]
unsafe fn narrow_units<'a>(text: *const u8) -> &'a [u8] {
    if text.is_null() {
        return &[];
    }
    // SAFETY: the caller's contract.
    unsafe { core::ffi::CStr::from_ptr(text.cast()) }.to_bytes()
}

/// The units before the NUL of a UTF-16 string of the adapter table, none for a null pointer.
///
/// # Safety
/// `text` is null or points at a NUL-terminated UTF-16 string that lives for `'a`.
#[cfg(windows)]
unsafe fn wide_units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    let mut len = 0;
    // SAFETY: the caller's contract: every unit up to the NUL is readable.
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: the `len` units before the NUL, read above.
    unsafe { core::slice::from_raw_parts(text, len) }
}

/// The IP address a Windows `SOCKADDR` of the adapter table holds, or `None` for another family.
#[cfg(windows)]
fn windows_sockaddr_ip(
    sa: *const windows_sys::Win32::Networking::WinSock::SOCKADDR,
) -> Option<IpAddr> {
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};

    if sa.is_null() {
        return None;
    }
    // SAFETY: a non-null `lpSockaddr` of a unicast entry points at an address of the size its
    // family says; the family is read first and the wider form only when it is the one named.
    unsafe {
        match (*sa).sa_family {
            AF_INET => {
                let v4 = &*(sa.cast::<SOCKADDR_IN>());
                Some(IpAddr::from(v4.sin_addr.S_un.S_addr.to_ne_bytes()))
            }
            AF_INET6 => {
                let v6 = &*(sa.cast::<SOCKADDR_IN6>());
                Some(IpAddr::from(v6.sin6_addr.u.Byte))
            }
            _ => None,
        }
    }
}

#[cfg(all(test, feature = "host-multicast"))]
mod tests {
    use super::*;

    wz_runtime_coop::with_heap_link_seams! {
    /// What a link's interface came to is read off what the link laid again would stand on: another
    /// interface or another address is a move, and none at all, for a name no interface has, one
    /// that is down or one that holds no address yet, is an absence the link waits out. CONTROLS: an
    /// answer that is as the link stands, and one that could not be read, leave it. An address is
    /// asked for its holders alone. Turned red by an answer of the index or of the address alone, by
    /// an absence read as a move, and by a move the next join would lay as it is.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_links_interface_moved_where_the_link_would_be_laid_elsewhere_and_is_away_where_nowhere() {
        use Standing::{Away, Here, Moved};
        let at = |index, address| {
            Ok(Some(MulticastInterface {
                index,
                address: ip(address),
            }))
        };
        let own = ip("10.0.0.1");
        let unasked = |what: &str| -> ! { panic!("{what} is not asked") };
        for (there, by_name, by_name_alone, case) in [
            (at(3, "10.0.0.1"), Here, Here, "as it was"),
            (at(3, "10.0.0.2"), Moved, Here, "another address"),
            (at(4, "10.0.0.1"), Moved, Moved, "its address on another"),
            (at(4, "10.0.0.2"), Moved, Moved, "another interface"),
            (Ok(None), Away, Away, "no address yet"),
            (Err(IfaceResolveError::NotFound), Away, Away, "none"),
            (Err(IfaceResolveError::NotUp), Away, Away, "down"),
            (Err(IfaceResolveError::NotRunning), Away, Away, "no carrier"),
            (Err(IfaceResolveError::Undetermined), Here, Here, "unread"),
        ] {
            let named = |laid| {
                let chosen = || unasked("the host's choice");
                listed_standing(3, laid, |_| there, chosen, |_, _| unasked("an address"))
            };
            assert_eq!(named(LaidOn::Name("lan7", Some(own))), by_name, "{case}");
            assert_eq!(named(LaidOn::Name("lan7", None)), by_name_alone, "{case}");
            let chosen = listed_standing(
                3,
                LaidOn::Choice(own),
                |_| unasked("a name"),
                || there,
                |_, _| unasked("an address"),
            );
            assert_eq!(chosen, by_name, "{case}");
        }
        for (held, stands, case) in [
            (&[3u32][..], Here, "held there"),
            (&[4, 3], Here, "held there too"),
            (&[4], Moved, "held elsewhere"),
            (&[], Away, "held nowhere"),
        ] {
            let holders = |address, out: &mut [u32]| {
                assert_eq!(address, own);
                out[..held.len()].copy_from_slice(held);
                Ok(Kept {
                    len: held.len(),
                    more: false,
                })
            };
            let laid = LaidOn::Address(own);
            let asked = || unasked("the host's choice");
            let told = listed_standing(3, laid, |_| unasked("a name"), asked, holders);
            assert_eq!(told, stands, "{case}");
        }
    }

    /// A link laid by an address stands while its interface holds that one, is told returned once
    /// where it was given at another time, of either family, or is back after it was gone or had no
    /// network, though it is told by the same interface, address and time, and moved where the table
    /// has it elsewhere. While it is away it is away, and a system that does not say leaves the link.
    /// The table of adapters is read only where the address is gone. Turned red by a link judged by
    /// the table alone (`listed_standing`), by an absence not kept, or by a return told again
    /// (`GivenAddress::stands`).
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_link_stands_by_the_address_it_was_laid_by_and_not_by_one_given_again() {
        use AddressNow::{Down, Gone, Unread};
        use Standing::{Away, Here, Moved, Returned};

        let held = |at| AddressNow::Held { at, index: 3 };
        let unread = || panic!("the table is read for an address that is not gone");
        for own in [ip("10.0.0.5"), ip("fe80::5")] {
            let laid = GivenAddress::stated(own, 6, 40);
            let mut stays = laid;
            for now in [held(40), Unread, held(40)] {
                assert_eq!(stays.stands(now, unread), Here, "{own} {now:?}");
            }
            assert_eq!(stays, laid, "nothing was gone");
            assert_eq!(stays.stands(held(41), unread), Returned, "{own} given again");
            assert_eq!(stays.stands(held(41), unread), Here, "{own} told once");
            for (gone, table) in [(Gone, Away), (Down, Away)] {
                let mut left = laid;
                assert_eq!(left.stands(gone, || table), Away, "{own} {gone:?}");
                assert_eq!(left.stands(Unread, unread), Here, "{own}: not said");
                assert_eq!(left.stands(held(40), unread), Returned, "{own} back {gone:?}");
                assert_eq!(left, laid, "{own}: held as it was given");
            }
            for (table, stands) in [(Away, Away), (Moved, Moved), (Here, Moved)] {
                let mut left = laid;
                assert_eq!(left.stands(Gone, || table), stands, "{own} {table:?}");
            }
        }
    }

    /// The host's loopback address is held as it was given for as long as nobody takes it, and an
    /// address the loopback does not hold, or an interface that is none, is given to no link. Turned
    /// red by a row or a code read as the system does not write it (`address_row`, `address_now`).
    #[cfg(all(windows, feature = "host-multicast"))]
    #[test]
    fn the_loopbacks_address_is_held_as_it_was_given() {
        let own = IpAddr::V4(crate::windows::loopback_v4().expect("the host's loopback"));
        let mut index = [0u32];
        interface_indices_of_address(own, &mut index).expect("the table of adapters");
        let given = given_address(own, index[0]).expect("the loopback holds its address");
        for _ in 0..2 {
            let held = AddressNow::Held {
                at: given.given_at,
                index: index[0],
            };
            assert_eq!(address_now(&given), held);
        }
        let elsewhere = ip("192.0.2.1");
        assert_eq!(given_address(elsewhere, index[0]), None);
        assert_eq!(given_address(own, 0), None, "no interface was named");
        let none = GivenAddress::stated(elsewhere, given.interface, given.given_at);
        assert_eq!(address_now(&none), AddressNow::Gone, "not its address");
        let nowhere = GivenAddress::stated(own, u64::MAX, given.given_at);
        assert_eq!(address_now(&nowhere), AddressNow::Gone, "no such interface");
    }

    /// The host's loopback stands as a link was laid on it, by its name, by its address or by
    /// neither, and an address no interface holds is away. Turned red by a question whose request or
    /// answer is laid out as the kernel does not read or write it (`asked::stands`).
    #[cfg(all(target_os = "linux", feature = "host-multicast"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test asks the host's interfaces, which the interpreter does not have"
    )]
    fn the_loopback_stands_as_a_link_was_laid_on_it() {
        let own = ip("127.0.0.1");
        let index = index_of_name_bytes(b"lo");
        assert_ne!(index, 0, "the host's loopback");
        for laid in [
            LaidOn::Name("lo", Some(own)),
            LaidOn::Name("lo", None),
            LaidOn::Address(own),
            LaidOn::Choice(own),
        ] {
            assert_eq!(standing(index, laid, false), Standing::Here, "{laid:?}");
        }
        let elsewhere = LaidOn::Address(ip("192.0.2.1"));
        assert_eq!(standing(index, elsewhere, false), Standing::Away);
        let none = LaidOn::Name("no-such-lan", None);
        assert_eq!(standing(index, none, false), Standing::Away);
    }
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("an address")
    }

    /// An adapter a test states, its names held as text and laid out as the adapter table lays
    /// them (`AdapterName` in bytes, `FriendlyName` and `Description` in UTF-16) for each visit.
    struct AdapterRow {
        ipv6_if_index: u32,
        up: bool,
        unicast: alloc::vec::Vec<IpAddr>,
        names: [alloc::string::String; 3],
    }

    /// `question` asked of each of `rows` in order, as the walk of the table asks it.
    fn ask_rows(rows: &[AdapterRow], question: &mut AdapterQuestion<'_, '_>) {
        for row in rows {
            ask_row(row, true, question);
        }
    }

    /// How far past a row's IPv6 index its IPv4 one is, so an answer says which of them it read.
    const V4_INDEX_PAST: u32 = 100;

    /// `question` asked of `row`, an adapter that carries groups or not.
    fn ask_row(row: &AdapterRow, carries_groups: bool, question: &mut AdapterQuestion<'_, '_>) {
        let friendly_name: alloc::vec::Vec<u16> = row.names[1].encode_utf16().collect();
        let description: alloc::vec::Vec<u16> = row.names[2].encode_utf16().collect();
        question.visit(&Adapter {
            ipv6_if_index: row.ipv6_if_index,
            if_index: row.ipv6_if_index + V4_INDEX_PAST,
            up: row.up,
            carries_groups,
            unicast: &row.unicast,
            adapter_name: row.names[0].as_bytes(),
            friendly_name: &friendly_name,
            description: &description,
        });
    }

    /// The adapter a group of either family is joined on whose interface is left to the host is the
    /// first of the table's order that is up, carries groups and holds an address of the family, by
    /// its `AdapterName`; none is named where there is none, nor where an adapter answers to the word
    /// itself, whether or not that one is up. Turned red by an adapter taken that is down, a
    /// loopback, without multicast or of the other family, by a later one taken, or by the word read
    /// ahead of an adapter's name.
    #[test]
    fn a_group_left_to_the_host_is_joined_on_the_first_adapter_that_carries_it() {
        let named = |names: [&str; 3]| names.map(alloc::string::String::from);
        let row = |id, up, unicast: &[&str], friendly: &str| AdapterRow {
            ipv6_if_index: 1,
            up,
            unicast: unicast.iter().map(|address| ip(address)).collect(),
            names: named([id, friendly, "an adapter"]),
        };
        let mut rows = alloc::vec![
            (
                row("{LO}", true, &["127.0.0.1", "::1", "10.9.9.9"], "Loopback"),
                false
            ),
            (
                row("{DOWN}", false, &["10.0.0.1", "fe80::1"], "Ethernet"),
                true
            ),
            (row("{V6}", true, &["fe80::2"], "Ethernet 2"), true),
            (
                row("{A}", true, &["10.0.0.3", "fe80::3"], "Ethernet 3"),
                true
            ),
            (row("{B}", true, &["10.0.0.4"], "Wi-Fi"), true),
        ];
        let first = |rows: &[(AdapterRow, bool)], v6| {
            let mut named = alloc::vec::Vec::new();
            let ask = |question: &mut AdapterQuestion<'_, '_>| {
                for (row, carries_groups) in rows {
                    ask_row(row, *carries_groups, question);
                }
                true
            };
            name_group_adapter_in(&ask, "auto", v6, &mut |name| {
                named.push(alloc::string::String::from(name));
            });
            named
        };
        assert_eq!(first(&rows, false), ["{A}"]);
        assert_eq!(first(&rows, true), ["{V6}"]);
        assert!(first(&rows[..2], false).is_empty(), "none carries it");
        name_group_adapter_in(&|_| false, "auto", false, &mut |name| {
            panic!("a table that was not read names {name}")
        });
        rows.push((row("{REAL}", false, &[], "auto"), true));
        assert!(first(&rows, false).is_empty(), "an adapter has the name");
    }

    /// What `interface_names_of_address` hands `each` of a table of `rows` for an address the
    /// adapter table answers.
    fn adapter_names_of(rows: &[AdapterRow], address: IpAddr, each: &mut dyn FnMut(&str)) {
        let mut unnamed = false;
        ask_rows(
            rows,
            &mut AdapterQuestion::NamesOf {
                address: address.to_canonical(),
                each,
                unnamed: &mut unnamed,
            },
        );
        assert!(!unnamed, "every name a test states is text");
    }

    /// What `interface_indices_of_address` keeps of a table of `rows`.
    fn adapter_indices_of(rows: &[AdapterRow], address: IpAddr) -> alloc::vec::Vec<u32> {
        let mut out = [0u32; 8];
        let mut fold = Fold::new(&mut out);
        ask_rows(
            rows,
            &mut AdapterQuestion::IndicesOf {
                address,
                out: &mut fold,
            },
        );
        fold.held().to_vec()
    }

    /// What `interface_named` answers of a table of `rows`.
    fn adapter_of_name(
        rows: &[AdapterRow],
        name: &str,
        v6: bool,
    ) -> Result<Option<MulticastInterface>, IfaceResolveError> {
        let mut first = None;
        let mut seen = Seen::default();
        ask_rows(
            rows,
            &mut AdapterQuestion::FirstOfName {
                name,
                v6,
                first: &mut first,
                seen: &mut seen,
            },
        );
        seen.usable().map(|()| first)
    }

    /// An adapter answers to a name in the table's own units, a wide name outside ASCII among
    /// them, and an `AdapterName` that is not text leaves the names of the unspecified address
    /// undetermined, the adapter not named. Turned red by a name compared after a lossy decoding,
    /// by a question that skips an unnamed adapter in silence, or one that names it.
    #[test]
    fn an_adapter_is_named_in_the_tables_own_units() {
        let wide: alloc::vec::Vec<u16> = "Ethernet \u{e4}".encode_utf16().collect();
        let unicast = [ip("10.0.0.9")];
        let named = Adapter {
            ipv6_if_index: 9,
            if_index: 0,
            up: true,
            carries_groups: true,
            unicast: &unicast,
            adapter_name: b"{A9}",
            friendly_name: &wide,
            description: &[],
        };
        assert!(named.answers_to("Ethernet \u{e4}"));
        assert!(named.answers_to("{A9}"));
        assert!(!named.answers_to("Ethernet"));
        assert!(
            !named.answers_to("Ethernet \u{fffd}"),
            "no lossy form of the name"
        );
        let unnamed_adapter = Adapter {
            adapter_name: &[0xff, b'{'],
            ..named
        };
        let mut handed = 0;
        let mut unnamed = false;
        AdapterQuestion::NamesOf {
            address: ip("0.0.0.0"),
            each: &mut |_| handed += 1,
            unnamed: &mut unnamed,
        }
        .visit(&unnamed_adapter);
        assert!(unnamed, "an AdapterName that is not text is noted");
        assert_eq!(handed, 0, "and not handed out");
    }

    /// The Windows adapter table names the adapters that hold an address by their `AdapterName`,
    /// as upstream does: one for each that holds it, an IPv4 address in its mapped form as the
    /// IPv4 one, every adapter for the unspecified address, and none for an address no adapter
    /// holds. Turned red by a name other than the `AdapterName` (`names[0]`), a mapped address
    /// compared as it is, or the unspecified address naming none.
    #[test]
    fn an_address_names_every_adapter_that_holds_it_by_its_adapter_name() {
        use alloc::borrow::ToOwned;
        use alloc::string::String;
        use alloc::vec::Vec;

        let names = |adapter: &str| {
            [
                adapter.to_owned(),
                "Ethernet".to_owned(),
                "Intel(R) Ethernet".to_owned(),
            ]
        };
        let rows = alloc::vec![
            AdapterRow {
                ipv6_if_index: 1,
                up: true,
                unicast: alloc::vec![ip("127.0.0.1"), ip("::1")],
                names: names("{LOOPBACK}"),
            },
            AdapterRow {
                ipv6_if_index: 12,
                up: true,
                unicast: alloc::vec![ip("fe80::5"), ip("10.0.0.5")],
                names: names("{A}"),
            },
            AdapterRow {
                ipv6_if_index: 14,
                up: true,
                unicast: alloc::vec![ip("fe80::5")],
                names: names("{B}"),
            },
        ];
        let of = |address: &str| {
            let mut named: Vec<String> = Vec::new();
            adapter_names_of(&rows, ip(address), &mut |name: &str| {
                named.push(name.to_owned());
            });
            named
        };
        assert_eq!(of("10.0.0.5"), ["{A}"]);
        assert_eq!(of("::ffff:10.0.0.5"), ["{A}"], "the mapped form");
        assert_eq!(of("fe80::5"), ["{A}", "{B}"]);
        assert!(of("192.0.2.1").is_empty());
        assert_eq!(of("0.0.0.0"), ["{LOOPBACK}", "{A}", "{B}"]);
    }

    /// The Windows adapter table's answer: an address selects the `Ipv6IfIndex` of every adapter
    /// that holds it, for an IPv4 address as for an IPv6 one, and one no adapter holds selects none.
    #[test]
    fn an_address_selects_the_index_of_every_adapter_that_holds_it() {
        let rows = alloc::vec![
            AdapterRow {
                ipv6_if_index: 1,
                up: true,
                unicast: alloc::vec![ip("::1"), ip("127.0.0.1")],
                names: Default::default(),
            },
            AdapterRow {
                ipv6_if_index: 12,
                up: true,
                unicast: alloc::vec![ip("fe80::5"), ip("10.0.0.5")],
                names: Default::default(),
            },
            AdapterRow {
                ipv6_if_index: 14,
                up: true,
                unicast: alloc::vec![ip("fe80::5")],
                names: Default::default(),
            },
        ];
        assert_eq!(adapter_indices_of(&rows, ip("10.0.0.5")), [12]);
        assert_eq!(adapter_indices_of(&rows, ip("::1")), [1]);
        assert_eq!(adapter_indices_of(&rows, ip("fe80::5")), [12, 14]);
        assert!(adapter_indices_of(&rows, ip("192.0.2.1")).is_empty());
    }

    #[cfg(unix)]
    mod posix {
        use super::*;
        use alloc::borrow::ToOwned;
        use core::net::{Ipv4Addr, Ipv6Addr};

        /// One row of a table made for a test.
        fn row(
            name: &str,
            index: u32,
            flags: (bool, bool, bool),
            address: Option<&str>,
        ) -> InterfaceRow {
            InterfaceRow {
                name: name.to_owned(),
                index,
                up: flags.0,
                running: flags.1,
                multicast: flags.2,
                loopback: name == "lo",
                address: address.map(ip),
            }
        }

        const MULTICAST: (bool, bool, bool) = (true, true, true);

        /// A loopback (no multicast flag), an Ethernet interface with an IPv6 address ahead of two
        /// IPv4 ones and a multicast address it has joined, a wireless one, one that is down, one
        /// that is up with no carrier, and one that holds IPv6 alone.
        fn table() -> InterfaceTable {
            InterfaceTable::from_rows(alloc::vec![
                row("lo", 1, (true, true, false), None),
                row("lo", 1, (true, true, false), Some("127.0.0.1")),
                row("lo", 1, (true, true, false), Some("::1")),
                row("eth0", 2, MULTICAST, None),
                row("eth0", 2, MULTICAST, Some("fe80::5")),
                row("eth0", 2, MULTICAST, Some("224.0.0.251")),
                row("eth0", 2, MULTICAST, Some("10.0.0.5")),
                row("eth0", 2, MULTICAST, Some("10.0.0.6")),
                row("wlan0", 3, MULTICAST, Some("192.168.1.9")),
                row("down0", 4, (false, false, true), Some("10.9.0.1")),
                row("nocarrier0", 5, (true, false, true), Some("10.8.0.1")),
                row("v6only", 6, MULTICAST, Some("fd00::6")),
                row("v6only", 6, MULTICAST, Some("fe80::5")),
            ])
        }

        /// The names of the interfaces that hold an address, `table`'s and none other's.
        fn names(address: &str) -> (bool, alloc::vec::Vec<alloc::string::String>) {
            let mut named = alloc::vec::Vec::new();
            let answered = table().names_of_address(ip(address), &mut |name: &str| {
                named.push(name.to_owned());
            });
            (answered, named)
        }

        /// The interface a group of either family is joined on whose interface is left to the host is
        /// the first of the table's order that is up with a carrier, carries multicast, is no
        /// loopback and holds an address of the family; none is named where there is none, nor where
        /// an interface has the word as its name, whether or not that one is up. An interface ahead
        /// of the others is the one named once it is up and has its carrier, and each one named is
        /// one its join by the name takes. Turned red by an interface taken that is down, without a
        /// carrier or multicast, a loopback or of the other family, by a later one taken, or by the
        /// word read ahead of an interface's name.
        #[test]
        fn a_group_left_to_the_host_is_joined_on_the_first_interface_that_carries_it() {
            let first = |rows: &[InterfaceRow], v6| {
                let mut named = alloc::vec::Vec::new();
                let table = InterfaceTable::from_rows(rows.to_vec());
                table.name_group_interface("auto", v6, &mut |name: &str| {
                    let joined = table.interface_named(name, v6);
                    assert!(matches!(joined, Ok(Some(_))), "{name}: {joined:?}");
                    named.push(name.to_owned());
                });
                named
            };
            const DOWN: (bool, bool, bool) = (false, false, true);
            let ahead = |flags| row("wlan0", 3, flags, Some("192.168.1.9"));
            let rows = |wlan| {
                alloc::vec![
                    row("lo", 1, MULTICAST, Some("127.0.0.1")),
                    row("lo", 1, MULTICAST, Some("10.9.9.9")),
                    row("lo", 1, MULTICAST, Some("fd00::1")),
                    ahead(wlan),
                    row("tun0", 6, (true, true, false), Some("10.7.0.1")),
                    row("v6only", 7, MULTICAST, Some("fe80::7")),
                    row("eth0", 2, MULTICAST, Some("224.0.0.251")),
                    row("eth0", 2, MULTICAST, Some("10.0.0.5")),
                    row("eth1", 8, MULTICAST, Some("10.0.1.5")),
                ]
            };
            let mut table = rows(DOWN);
            assert_eq!(first(&table, false), ["eth0"]);
            assert_eq!(first(&table, true), ["v6only"]);
            assert_eq!(first(&rows(MULTICAST), false), ["wlan0"], "it is up now");
            let unplugged = rows((true, false, true));
            assert_eq!(first(&unplugged, false), ["eth0"], "past one unplugged");
            assert!(
                first(&unplugged[..6], false).is_empty(),
                "it alone is not fit"
            );
            assert!(first(&table[..3], false).is_empty(), "the loopback alone");
            assert!(first(&table[..3], true).is_empty(), "the loopback alone");
            assert!(first(&table[..6], false).is_empty(), "none is fit");
            table.push(row("auto", 9, DOWN, None));
            assert!(first(&table, false).is_empty(), "an interface has the name");
            name_group_interface_in(
                &|_: &mut dyn FnMut(Entry<'_>)| false,
                "auto",
                false,
                &mut |name: &str| panic!("a list that was not read names {name}"),
            );
        }

        /// An address names every interface that holds it, once for each of its entries that holds
        /// it: one two interfaces hold names both, an IPv4 address in its mapped form is the IPv4
        /// one, the unspecified address names every entry (upstream's wildcard rule), and one no
        /// interface holds names none, which is an answer. Turned red by a walk that compares the
        /// address as an IPv6 socket reports it, that names nothing of the unspecified address, or
        /// that answers `false` for an address no interface holds.
        #[test]
        fn an_address_names_every_interface_that_holds_it() {
            let one = |name: &str| (true, alloc::vec![name.to_owned()]);
            assert_eq!(names("10.0.0.5"), one("eth0"));
            assert_eq!(names("::ffff:10.0.0.5"), one("eth0"), "the mapped form");
            assert_eq!(names("::1"), one("lo"));
            assert_eq!(
                names("fe80::5"),
                (true, alloc::vec!["eth0".to_owned(), "v6only".to_owned()])
            );
            assert_eq!(names("192.0.2.1"), (true, alloc::vec::Vec::new()));
            let every: alloc::vec::Vec<alloc::string::String> =
                table().rows.iter().map(|row| row.name.clone()).collect();
            assert_eq!(names("0.0.0.0"), (true, every.clone()));
            assert_eq!(names("::"), (true, every));
        }

        /// An entry that would be named and whose name is not text leaves the answer undetermined
        /// rather than short of that interface; an entry that would not be named is not read. A
        /// list that cannot be read is undetermined too. Turned red by a walk that skips such a
        /// name and answers `true`.
        #[test]
        fn a_name_that_is_not_text_leaves_the_answer_undetermined() {
            let source = |visit: &mut dyn FnMut(Entry<'_>)| {
                visit(Entry {
                    name: b"eth\xff",
                    index: Some(7),
                    up: true,
                    running: true,
                    multicast: true,
                    loopback: false,
                    address: Some(ip("10.0.0.7")),
                });
                true
            };
            let mut named = 0;
            assert!(!names_of_address_in(
                &source,
                ip("10.0.0.7"),
                &mut |_: &str| {
                    named += 1;
                }
            ));
            assert!(names_of_address_in(
                &source,
                ip("10.0.0.8"),
                &mut |_: &str| {
                    named += 1;
                }
            ));
            assert!(!names_of_address_in(
                &|_: &mut dyn FnMut(Entry<'_>)| false,
                ip("10.0.0.7"),
                &mut |_: &str| named += 1,
            ));
            assert_eq!(named, 0, "nothing named");
        }

        /// A scouting window asks by the first address of its group's family of each interface
        /// that is up, running and can carry multicast: past an address of the other family and a
        /// joined group ahead of it, short of the second one of the family, and nothing from a
        /// loopback, a down interface, one with no carrier, or one that holds no address of the
        /// family. Turned red by a walk that asks an IPv6 group by the interfaces' IPv4 addresses,
        /// or names an interface by another's index.
        #[test]
        fn a_window_asks_by_the_first_address_of_its_family_of_each_multicast_interface() {
            let mut held = [MulticastInterface::EMPTY; 4];
            assert_eq!(
                table().multicast_interface_addresses(false, &mut held),
                Kept {
                    len: 2,
                    more: false
                }
            );
            let of = |index, address| MulticastInterface {
                index,
                address: ip(address),
            };
            assert_eq!(held[..2], [of(2, "10.0.0.5"), of(3, "192.168.1.9")]);
            assert_eq!(
                table().multicast_interface_addresses(true, &mut held),
                Kept {
                    len: 2,
                    more: false
                }
            );
            assert_eq!(held[..2], [of(2, "fe80::5"), of(6, "fd00::6")]);
            assert_eq!(
                InterfaceTable::default().multicast_interface_addresses(false, &mut held),
                Kept::default()
            );
        }

        /// Under zenoh-pico's rule a window asks by the first address of its family of each
        /// interface that is up: a loopback and an interface with no carrier among them, as
        /// zenoh-pico's scout iterator asks of an entry its family and `IFF_UP` alone, and never a
        /// down one, a group's address or the second address of an interface. Turned red by a walk
        /// that holds zenoh-pico's scout to zenoh's carrier and multicast flags, which finds nobody
        /// on a host whose loopback is its only interface.
        #[test]
        fn a_window_under_picos_rule_asks_by_every_interface_that_is_up() {
            let of = |index, address| MulticastInterface {
                index,
                address: ip(address),
            };
            let mut held = [MulticastInterface::EMPTY; 8];
            let kept = table().interface_addresses(InterfaceRule::Up, false, &mut held);
            assert_eq!(
                held[..kept.len],
                [
                    of(1, "127.0.0.1"),
                    of(2, "10.0.0.5"),
                    of(3, "192.168.1.9"),
                    of(5, "10.8.0.1")
                ]
            );
            let kept = table().interface_addresses(InterfaceRule::Up, true, &mut held);
            assert_eq!(
                held[..kept.len],
                [of(1, "::1"), of(2, "fe80::5"), of(6, "fd00::6")]
            );
            let loopback_alone = InterfaceTable::from_rows(alloc::vec![row(
                "lo",
                1,
                (true, true, false),
                Some("127.0.0.1")
            )]);
            let kept = loopback_alone.interface_addresses(InterfaceRule::Up, false, &mut held);
            assert_eq!(held[..kept.len], [of(1, "127.0.0.1")]);
            assert_eq!(
                loopback_alone.interface_addresses(
                    InterfaceRule::CarriesMulticast,
                    false,
                    &mut held
                ),
                Kept::default(),
                "zenoh's rule asks a loopback nothing"
            );
            assert_eq!(InterfaceRule::of(true), InterfaceRule::CarriesMulticast);
            assert_eq!(InterfaceRule::of(false), InterfaceRule::Up);
        }

        /// A buffer with less room than the answer keeps the answer's first rows, in order, and
        /// says one was left out; a buffer of no room keeps none and says so. Turned red by a fold
        /// that writes past its room, keeps a later row in place of an earlier one, or loses the
        /// mark of what it left out.
        #[test]
        fn a_buffer_shorter_than_the_answer_keeps_its_first_rows_and_says_so() {
            let mut one = [MulticastInterface::EMPTY; 1];
            assert_eq!(
                table().multicast_interface_addresses(false, &mut one),
                Kept { len: 1, more: true }
            );
            assert_eq!(one[0].address, ip("10.0.0.5"));
            let mut none: [u32; 0] = [];
            assert_eq!(
                table().indices_of_address(ip("fe80::5"), &mut none),
                Kept { len: 0, more: true }
            );
        }

        /// An answer is kept once, by what its question tells answers apart by: an index two entries
        /// of one interface give, and one row for each interface asked by, whose second address is another row's answer and not one left out.
        /// Turned red by a fold that keeps the same answer again, or marks one it holds as left out.
        #[test]
        fn an_answer_held_already_is_not_kept_again() {
            let twice = InterfaceTable::from_rows(alloc::vec![
                row("eth0", 2, MULTICAST, Some("10.0.0.5")),
                row("eth0", 2, MULTICAST, Some("10.0.0.5")),
                row("eth0", 2, MULTICAST, Some("10.0.0.6")),
            ]);
            let one = Kept {
                len: 1,
                more: false,
            };
            let mut index = [0u32; 1];
            assert_eq!(twice.indices_of_address(ip("10.0.0.5"), &mut index), one);
            assert_eq!(index, [2]);
            let mut asked = [MulticastInterface::EMPTY; 1];
            assert_eq!(twice.multicast_interface_addresses(false, &mut asked), one);
            assert_eq!(asked[0].address, ip("10.0.0.5"));
        }

        /// A walk that could not read its entries answers that, never an empty answer: each
        /// question over a source that reads nothing. Turned red by a question that reads an
        /// unread list as one with no interface.
        #[test]
        fn a_list_that_could_not_be_read_is_an_answer_of_its_own() {
            let unread: Source<'_> = &|_: &mut dyn FnMut(Entry<'_>)| false;
            for asked in [
                Asked::Multicast,
                Asked::Up,
                Asked::Routable,
                Asked::Named(b"eth0"),
            ] {
                assert_eq!(
                    interfaces_in(unread, asked, false, &mut [MulticastInterface::EMPTY; 4]),
                    Err(IfaceResolveError::Undetermined)
                );
            }
            assert_eq!(
                indices_of_address_in(unread, ip("10.0.0.5"), &mut [0u32; 4]),
                None
            );
        }

        /// An unpinned link of either family takes the first unicast address of that family of the
        /// interfaces that can carry multicast, in the table's order, with its interface's index:
        /// never a group address, a loopback's (whatever its flags say), or one of a down interface
        /// or one without carrier; a table that holds none of the family answers none. Turned red by
        /// a link that takes a later address, one of the other family or a loopback, or the index
        /// of another interface.
        #[test]
        fn a_link_takes_the_first_routable_address_of_its_family_and_its_interface() {
            assert_eq!(
                table().link_interface(false),
                Some(MulticastInterface {
                    index: 2,
                    address: ip("10.0.0.5")
                })
            );
            assert_eq!(
                table().link_interface(true),
                Some(MulticastInterface {
                    index: 2,
                    address: ip("fe80::5")
                })
            );
            let loopback_first = InterfaceTable::from_rows(alloc::vec![
                row("lo", 1, MULTICAST, Some("127.0.0.1")),
                row("lo", 1, MULTICAST, Some("::1")),
                row("down0", 4, (false, false, true), Some("10.9.0.1")),
                row("eth1", 7, MULTICAST, Some("224.0.0.251")),
                row("eth1", 7, MULTICAST, Some("fd00::7")),
                row("eth1", 7, MULTICAST, Some("10.7.0.1")),
            ]);
            assert_eq!(
                loopback_first.link_interface(false),
                Some(MulticastInterface {
                    index: 7,
                    address: ip("10.7.0.1")
                })
            );
            assert_eq!(
                loopback_first.link_interface(true),
                Some(MulticastInterface {
                    index: 7,
                    address: ip("fd00::7")
                })
            );
            let v4_only =
                InterfaceTable::from_rows(alloc::vec![row("eth0", 2, MULTICAST, Some("10.0.0.5"))]);
            assert_eq!(v4_only.link_interface(true), None);
            assert_eq!(InterfaceTable::default().link_interface(false), None);
        }

        /// A named interface answers with its first address of the family asked for and its index,
        /// past its joined group and whether it can carry multicast or not; one that is absent,
        /// down or without carrier is refused for that, and one that is up and running and holds no
        /// address of the family answers with none. Turned red by a question that takes another
        /// interface's address, asks a named one whether it carries multicast, or answers an
        /// interface that is not usable as one that holds nothing.
        #[test]
        fn a_named_interface_answers_with_its_first_address_or_why_not() {
            let table = table();
            let of = |index, address| {
                Ok(Some(MulticastInterface {
                    index,
                    address: ip(address),
                }))
            };
            assert_eq!(table.interface_named("eth0", false), of(2, "10.0.0.5"));
            assert_eq!(table.interface_named("eth0", true), of(2, "fe80::5"));
            assert_eq!(table.interface_named("lo", false), of(1, "127.0.0.1"));
            assert_eq!(table.interface_named("wlan0", true), Ok(None));
            for (name, why) in [
                ("nope", IfaceResolveError::NotFound),
                ("down0", IfaceResolveError::NotUp),
                ("nocarrier0", IfaceResolveError::NotRunning),
            ] {
                for v6 in [false, true] {
                    assert_eq!(table.interface_named(name, v6), Err(why), "{name}");
                }
            }
        }

        /// An address selects the index of every interface that holds it, once each; an IPv4
        /// address in its mapped IPv6 form is the IPv4 address; the unspecified address and an
        /// address nobody holds select none.
        #[test]
        fn an_address_selects_the_index_of_every_interface_that_holds_it() {
            let table = table();
            let mut held = [0u32; 4];
            let kept = table.indices_of_address(ip("10.0.0.6"), &mut held);
            assert_eq!(held[..kept.len], [2]);
            let kept = table.indices_of_address(ip("fe80::5"), &mut held);
            assert_eq!(held[..kept.len], [2, 6]);
            let mapped = IpAddr::V6(Ipv4Addr::new(10, 0, 0, 5).to_ipv6_mapped());
            let kept = table.indices_of_address(mapped, &mut held);
            assert_eq!(held[..kept.len], [2]);
            assert_eq!(
                table.indices_of_address(IpAddr::V6(Ipv6Addr::UNSPECIFIED), &mut held),
                Kept::default()
            );
            assert_eq!(
                table.indices_of_address(ip("192.0.2.1"), &mut held),
                Kept::default()
            );
        }

        /// The host's own table: whatever it holds, an address a window asks by is of the family
        /// asked for and no group's. A host in a sandbox may list nothing but its loopback.
        #[test]
        fn the_hosts_table_is_read_and_answers_by_the_same_rules() {
            let table = InterfaceTable::read().expect("getifaddrs reads the host's table");
            for v6 in [false, true] {
                let mut held = [MulticastInterface::EMPTY; 64];
                let kept = table.multicast_interface_addresses(v6, &mut held);
                for interface in &held[..kept.len] {
                    assert!(
                        interface.address.is_ipv6() == v6 && !interface.address.is_multicast(),
                        "{}",
                        interface.address
                    );
                }
                let mut walked = [MulticastInterface::EMPTY; 64];
                assert_eq!(
                    multicast_interface_addresses(v6, &mut walked),
                    Some(kept),
                    "the free function reads the same table"
                );
                assert_eq!(walked[..kept.len], held[..kept.len]);
                let first: Vec<MulticastInterface> =
                    held[..kept.len].iter().take(WALKED).copied().collect();
                let mut handed = Vec::new();
                assert!(
                    walk_multicast_interfaces(v6, &mut |interface| handed.push(interface)),
                    "the host's list is read"
                );
                assert_eq!(
                    handed, first,
                    "the walk of the host's list answers what the table does"
                );
                let kept = table.interface_addresses(InterfaceRule::Up, v6, &mut held);
                let first: Vec<MulticastInterface> =
                    held[..kept.len].iter().take(WALKED).copied().collect();
                let mut handed = Vec::new();
                assert!(walk_interfaces(InterfaceRule::Up, v6, &mut |interface| {
                    handed.push(interface)
                }));
                assert_eq!(handed, first, "the walk under zenoh-pico's rule as well");
            }
        }

        /// Each question the host's list answers by its walk is the answer of the table read from
        /// it: the interface a link of each family takes, each named interface of each family or why
        /// not, and the indices of each address an entry holds, the walk asking an index of the
        /// system only for an entry that holds the address. Turned red by a walk that reads an
        /// entry otherwise than the table, or an index asked of another entry.
        #[test]
        fn the_hosts_list_answers_each_question_as_its_table_does() {
            let table = InterfaceTable::read().expect("getifaddrs reads the host's table");
            for v6 in [false, true] {
                assert_eq!(link_interface(v6), Ok(table.link_interface(v6)), "{v6}");
            }
            for row in &table.rows {
                for v6 in [false, true] {
                    assert_eq!(
                        interface_named(&row.name, v6),
                        table.interface_named(&row.name, v6),
                        "{}",
                        row.name
                    );
                }
                if let Some(address) = row.address {
                    let (mut walked, mut read) = ([0u32; 16], [0u32; 16]);
                    assert_eq!(
                        interface_indices_of_address(address, &mut walked),
                        Ok(table.indices_of_address(address, &mut read)),
                        "{address}"
                    );
                    assert_eq!(walked, read, "{address}");
                }
            }
            assert_eq!(
                interface_named("wz-no-such-interface", false),
                Err(IfaceResolveError::NotFound)
            );
        }

        /// The walk of the host's list, its iterator and the table read from it list the same
        /// entries in the same order, and each entry's index is the one its name finds. On Linux
        /// with `interface-list-no-heap` the walk reads the routing socket and the table
        /// `getifaddrs`, so this holds the one to the other. Turned red by a walk that skips an entry or reads a field otherwise than the
        /// table, or an index asked by a name cut short.
        #[test]
        fn the_walk_and_the_table_read_the_same_entries() {
            type Seen = (Vec<u8>, bool, bool, bool, Option<IpAddr>);
            let seen = |entry: Entry<'_>| -> Seen {
                (
                    entry.name.to_vec(),
                    entry.up,
                    entry.running,
                    entry.multicast,
                    entry.address,
                )
            };
            let table = InterfaceTable::read().expect("getifaddrs reads the host's table");
            let list = HostList::read().expect("getifaddrs reads the host's list");
            let listed: Vec<Seen> = list.entries().map(seen).collect();
            let read: Vec<Seen> = table.rows.iter().map(|row| seen(row.entry())).collect();
            assert_eq!(listed, read);
            let mut visited: Vec<Seen> = Vec::new();
            assert!(each_interface(&mut |entry| visited.push(seen(entry))));
            assert_eq!(visited, read);
            for row in &table.rows {
                assert_eq!(
                    row.index,
                    index_of_name_bytes(row.name.as_bytes()),
                    "{}",
                    row.name
                );
            }
            assert_eq!(index_of_name_bytes(b"wz-no-such-interface-name"), 0);
        }

        /// A name no interface has, and one that cannot be a name, find no index.
        #[test]
        fn a_name_no_interface_has_finds_no_index() {
            assert_eq!(index_of_name_bytes(b"wz-no-such"), 0);
            assert_eq!(index_of_name_bytes(b"bad\0name"), 0);
            assert_eq!(
                interface_indices_of_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED), &mut [0u32; 1]),
                Ok(Kept::default())
            );
        }

        /// A name that holds a NUL finds no index even where the text before the NUL names an
        /// interface the host has, and a name as long as the system's buffer finds none either.
        /// Turned red by a reader of an index that hands the system the name up to its NUL.
        #[test]
        fn a_name_with_a_nul_finds_no_index_of_the_name_before_it() {
            let table = InterfaceTable::read().expect("getifaddrs reads the host's list");
            let named = table
                .rows
                .iter()
                .find(|row| row.index != 0)
                .expect("the host has an interface with an index");
            assert_eq!(index_of_name_bytes(named.name.as_bytes()), named.index);
            let cut = alloc::format!("{}\0x", named.name);
            assert_eq!(index_of_name_bytes(cut.as_bytes()), 0);
            assert_eq!(index_of_name_bytes(&[b'a'; libc::IF_NAMESIZE]), 0);
        }
    }

    /// An `#iface=` name is the adapters that answer to it and are up: the first address of the
    /// family of the first of them that holds one, a group's address passed over, with that
    /// adapter's index for an IPv6 one and none for an IPv4 one. A name no adapter has is not found,
    /// one whose adapters are all down is not up, and one that holds nothing of the family answers
    /// with none. Turned red by a reading that takes the address or the index of an adapter that is
    /// down or holds nothing of the family, that reads one of the names alone, that takes a later
    /// adapter's answer, or that answers a name it knows nothing of as one it could not read.
    #[test]
    fn an_adapter_name_answers_with_its_addresses_and_its_index_or_why_not() {
        let named = |names: [&str; 3]| names.map(alloc::string::String::from);
        let rows = alloc::vec![
            AdapterRow {
                ipv6_if_index: 2,
                up: false,
                unicast: alloc::vec![ip("fe80::2"), ip("10.0.0.2")],
                names: named(["{A2}", "Ethernet", "Intel(R) Ethernet"]),
            },
            AdapterRow {
                ipv6_if_index: 0,
                up: true,
                unicast: alloc::vec![ip("224.0.0.251"), ip("10.0.0.4")],
                names: named(["{A4}", "Ethernet", "Realtek Ethernet"]),
            },
            AdapterRow {
                ipv6_if_index: 5,
                up: true,
                unicast: alloc::vec![ip("fe80::5"), ip("10.0.0.5")],
                names: named(["{A5}", "Ethernet", "Realtek Ethernet"]),
            },
            AdapterRow {
                ipv6_if_index: 7,
                up: false,
                unicast: alloc::vec![ip("fe80::7"), ip("192.168.1.7")],
                names: named(["{A7}", "Wi-Fi", "Wireless Adapter"]),
            },
        ];
        let of = |index, address| {
            Ok(Some(MulticastInterface {
                index,
                address: ip(address),
            }))
        };
        for name in ["{A5}", "Ethernet", "Realtek Ethernet"] {
            assert_eq!(
                adapter_of_name(&rows, name, true),
                of(5, "fe80::5"),
                "{name}"
            );
        }
        assert_eq!(
            adapter_of_name(&rows, "Ethernet", false),
            of(V4_INDEX_PAST, "10.0.0.4"),
            "the first adapter of the name that is up, with its IPv4 index"
        );
        let by_its_v4_index = of(V4_INDEX_PAST + 5, "10.0.0.5");
        assert_eq!(adapter_of_name(&rows, "{A5}", false), by_its_v4_index);
        assert_eq!(
            adapter_of_name(&rows, "{A4}", true),
            Ok(None),
            "up, and holds no address of the family to join an IPv6 group on"
        );
        for v6 in [false, true] {
            assert_eq!(
                adapter_of_name(&rows, "Wi-Fi", v6),
                Err(IfaceResolveError::NotUp)
            );
            assert_eq!(
                adapter_of_name(&rows, "eth0", v6),
                Err(IfaceResolveError::NotFound)
            );
        }
    }

    /// An adapter is named by any of its three names, the first address of a family a name stands
    /// for that of the first adapter of the name that holds one; a name no adapter answers to names
    /// none. Turned red by a reading of one of the names alone, or one that gave an address of the
    /// other family.
    #[test]
    fn an_adapter_is_named_by_any_of_its_names() {
        let named = |names: [&str; 3]| names.map(alloc::string::String::from);
        let rows = alloc::vec![
            AdapterRow {
                ipv6_if_index: 3,
                up: true,
                unicast: alloc::vec![ip("fe80::3")],
                names: named(["{A3}", "Ethernet", "Intel(R) Ethernet"]),
            },
            AdapterRow {
                ipv6_if_index: 4,
                up: true,
                unicast: alloc::vec![ip("fe80::4"), ip("10.0.0.4"), ip("10.0.0.5")],
                names: named(["{A4}", "Ethernet", "Realtek Ethernet"]),
            },
            AdapterRow {
                ipv6_if_index: 7,
                up: true,
                unicast: alloc::vec![ip("192.168.1.7")],
                names: named(["{A7}", "Wi-Fi", "Wireless Adapter"]),
            },
        ];
        let first = |name: &str| {
            adapter_of_name(&rows, name, false).map(|held| held.map(|first| first.address))
        };
        for name in ["{A7}", "Wi-Fi", "Wireless Adapter"] {
            assert_eq!(first(name), Ok(Some(ip("192.168.1.7"))), "{name}");
        }
        assert_eq!(
            first("Ethernet"),
            Ok(Some(ip("10.0.0.4"))),
            "the first adapter of the name that holds an IPv4 address, its first"
        );
        assert_eq!(first("{A3}"), Ok(None), "no IPv4 address");
        assert_eq!(first("wifi"), Err(IfaceResolveError::NotFound));
    }
}

/// The identifier `AdapterName` gives an adapter is its interface GUID in braces, upper case.
#[cfg(test)]
mod guid_tests {
    /// A GUID is written in its five groups, each in the byte order of its field. Turned red by a
    /// group written in memory order or lower case.
    #[test]
    fn an_interface_guid_is_written_as_adapter_name_writes_it() {
        let text = super::guid_text(
            0x4D36_E972,
            0xE325,
            0x11CE,
            [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
        );
        assert_eq!(&text, b"{4D36E972-E325-11CE-BFC1-08002BE10318}");
    }
}

/// The two tables of a Windows host compared: the adapter table upstream reads, and the system's
/// tables a link made after the open reads.
#[cfg(all(test, windows))]
mod adapter_table_tests {
    use super::*;
    use alloc::string::String;
    use std::println;
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

    /// The `AdapterName` of every row of the system's interface table that `ADAPTER_RULES` keeps,
    /// with every row's name and flags printed; `None` when the table could not be read.
    fn interface_table_names() -> Option<Vec<String>> {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
        };
        let mut head: *mut MIB_IF_TABLE2 = core::ptr::null_mut();
        // SAFETY: as `GetUnicastIpAddressTable`'s call in `unicast_table_names`.
        if unsafe { GetIfTable2(&mut head) } != 0 || head.is_null() {
            return None;
        }
        let table = MibTable(head);
        // SAFETY: as the rows of `unicast_table_names`.
        let rows: &[MIB_IF_ROW2] = unsafe {
            core::slice::from_raw_parts(
                core::ptr::addr_of!((*table.0).Table).cast(),
                (*table.0).NumEntries as usize,
            )
        };
        let mut kept = Vec::new();
        for row in rows {
            let guid = row.InterfaceGuid;
            let text = guid_text(guid.data1, guid.data2, guid.data3, guid.data4);
            let name = String::from_utf8_lossy(&text).into_owned();
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let keeps = ADAPTER_RULES
                .iter()
                .all(|rule| (flags >> rule.bit) & 1 == u8::from(rule.keeps));
            println!(
                "interface-table: {name} type={} flags={flags:08b} kept={keeps}",
                row.Type
            );
            if keeps && !kept.contains(&name) {
                kept.push(name);
            }
        }
        Some(kept)
    }

    /// Which rows of the interface table are adapters: the two lists printed, then held equal. Run
    /// on a Windows host to settle `ADAPTER_RULES`; until it reads green there, the unspecified
    /// address keeps the adapter table.
    #[test]
    #[ignore = "settles a rule against one host's two system tables; run where it is to be settled"]
    fn the_interface_table_names_the_adapters_the_adapter_table_lists() {
        let mut adapters: Vec<String> = Vec::new();
        assert!(
            interface_names_of_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED), &mut |name| {
                adapters.push(name.into())
            }),
            "the adapter table is read"
        );
        for name in &adapters {
            println!("adapter-table: {name}");
        }
        let interfaces = interface_table_names().expect("the interface table is read");
        let missing: Vec<&String> = adapters
            .iter()
            .filter(|name| !interfaces.contains(name))
            .collect();
        let extra: Vec<&String> = interfaces
            .iter()
            .filter(|name| !adapters.contains(name))
            .collect();
        for rule in ADAPTER_RULES {
            println!(
                "rule: {} bit {} keeps {} settled {}",
                rule.flag, rule.bit, rule.keeps, rule.settled
            );
        }
        println!("missing from the interface table: {missing:?}");
        println!("extra in the interface table: {extra:?}");
        assert!(missing.is_empty() && extra.is_empty());
    }

    /// Each adapter of this host that is up is found by its `AdapterName`, by its first address of
    /// each family with the index the family has there, by which the system finds that address's own
    /// row; the index of one that holds an IPv6 address is the one that address finds, and a name no
    /// adapter has is not found. Turned red by a table read for one family, an index of the other
    /// family or of another adapter, or a status read wrong.
    #[test]
    fn an_adapter_of_this_host_is_found_by_its_name() {
        let mut adapters: Vec<(String, [u32; 2], Vec<IpAddr>)> = Vec::new();
        assert!(
            each_adapter(u32::from(AF_UNSPEC), &mut |adapter| {
                if adapter.up && !adapter.unicast.is_empty() {
                    adapters.push((
                        String::from_utf8_lossy(adapter.adapter_name).into_owned(),
                        [adapter.if_index, adapter.ipv6_if_index],
                        adapter.unicast.to_vec(),
                    ));
                }
            }),
            "the adapter table is read"
        );
        assert!(!adapters.is_empty(), "the host's loopback is up");
        for (name, indices, unicast) in &adapters {
            for v6 in [false, true] {
                let first = unicast
                    .iter()
                    .find(|address| address.is_ipv6() == v6)
                    .map(|address| MulticastInterface {
                        index: indices[usize::from(v6)],
                        address: *address,
                    });
                assert_eq!(interface_named(name, v6), Ok(first), "{name}");
                // The row is asked for by the heap profile's group links alone.
                wz_runtime_coop::with_heap_link_seams! {
                    #[cfg(feature = "host-multicast")]
                    if let Some(MulticastInterface { index, address }) = first {
                        assert_ne!(index, 0, "{name}: 0 names no interface");
                        let row = address_row(address, 0, index).map(|_| ());
                        assert_eq!(row, Ok(()), "{name}: {address} by its index {index}");
                    }
                }
            }
            if let Some(v6) = unicast.iter().find(|address| address.is_ipv6()) {
                let mut held = [0u32; 16];
                let kept = interface_indices_of_address(*v6, &mut held).expect("the table");
                assert!(held[..kept.len].contains(&indices[1]), "{name} holds {v6}");
            }
        }
        assert_eq!(
            interface_named("wz-no-such-interface", true),
            Err(IfaceResolveError::NotFound)
        );
    }

    /// Every address an adapter holds is named, by the table of unicast addresses, as the adapter
    /// table names it. Turned red by an identifier written otherwise than `AdapterName`, or an
    /// address compared in another form.
    #[test]
    fn a_specified_address_is_named_as_the_adapter_table_names_it() {
        let mut addresses: Vec<IpAddr> = Vec::new();
        assert!(
            each_adapter(u32::from(AF_UNSPEC), &mut |adapter| {
                addresses.extend_from_slice(adapter.unicast)
            }),
            "the adapter table is read"
        );
        let mut compared = 0;
        for address in addresses {
            let mut upstream: Vec<String> = Vec::new();
            let mut unnamed = false;
            assert!(ask_adapters(
                u32::from(AF_UNSPEC),
                &mut AdapterQuestion::NamesOf {
                    address: address.to_canonical(),
                    each: &mut |name| upstream.push(name.into()),
                    unnamed: &mut unnamed,
                },
            ));
            assert!(!unnamed, "{address}");
            let mut ours: Vec<String> = Vec::new();
            assert!(unicast_table_names(address.to_canonical(), &mut |name| {
                ours.push(name.into())
            }));
            upstream.sort();
            ours.sort();
            assert_eq!(ours, upstream, "{address}");
            compared += 1;
        }
        assert!(compared > 0, "the host's adapters hold no address");
    }
}
