// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The local binding of a group link, read for the program's stack: `zext_group_binding_from_locator` reads the
//! locator a `ZEXT_LINK_GROUP` open is handed with the session's own reader of a group endpoint
//! (`wz_session_core::group_locator::parse_group_locator`, the one every engine opens a group's
//! sockets by), and writes the group, the address the sending side binds (`bind=`) and the
//! interface the receiving side joins on (`iface=`) into the program's struct
//! (`docs/design/zext-link-settings.md`, section 3).
//!
//! The binding is stated per link already, in the locator zenoh's grammar puts it in; this door is
//! a reading of it, not a second statement, so the program's stack and the system's sockets bind
//! the same link alike. It stores nothing and allocates nothing.

use core::ffi::{c_char, CStr};
use core::mem::size_of;
use core::net::{IpAddr, SocketAddr};

use wz_session_core::address_text::read_ip_addr;
use wz_session_core::group_locator::{
    parse_group_locator, read_udp_endpoint, GroupLocatorError, PairRule,
};

use crate::ffi::guarded;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::sized::{Out, SizedOut};

/// The family of a link's address (`ZEXT_LINK_ADDRESS_*`).
pub type zext_link_address_family_t = u8;
/// No address: the member is not stated.
pub const ZEXT_LINK_ADDRESS_NONE: zext_link_address_family_t = 0;
/// An IPv4 address, in the first four bytes of `address`.
pub const ZEXT_LINK_ADDRESS_IPV4: zext_link_address_family_t = 4;
/// An IPv6 address.
pub const ZEXT_LINK_ADDRESS_IPV6: zext_link_address_family_t = 6;

/// An address and port of a link, in a form a C program's stack reads without parsing text.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_address_t {
    /// `ZEXT_LINK_ADDRESS_*`.
    pub family: zext_link_address_family_t,
    /// Zero.
    pub reserved: u8,
    /// The port, in host order; 0 where none is stated.
    pub port: u16,
    /// The IPv6 scope, 0 otherwise.
    pub scope_id: u32,
    /// The address in network order; an IPv4 address in the first four bytes, the rest zero.
    pub address: [u8; 16],
}

impl zext_link_address_t {
    /// No address.
    pub const NONE: Self = Self {
        family: ZEXT_LINK_ADDRESS_NONE,
        reserved: 0,
        port: 0,
        scope_id: 0,
        address: [0; 16],
    };

    /// `ip` on `port`, in `scope_id` when it is an IPv6 address.
    fn of_ip(ip: IpAddr, port: u16, scope_id: u32) -> Self {
        let mut address = [0; 16];
        let family = match ip {
            IpAddr::V4(v4) => {
                address[..4].copy_from_slice(&v4.octets());
                ZEXT_LINK_ADDRESS_IPV4
            }
            IpAddr::V6(v6) => {
                address.copy_from_slice(&v6.octets());
                ZEXT_LINK_ADDRESS_IPV6
            }
        };
        Self {
            family,
            port,
            scope_id: if family == ZEXT_LINK_ADDRESS_IPV6 {
                scope_id
            } else {
                0
            },
            address,
            ..Self::NONE
        }
    }

    /// A socket address.
    fn of_socket(at: SocketAddr) -> Self {
        match at {
            SocketAddr::V4(v4) => Self::of_ip(IpAddr::V4(*v4.ip()), v4.port(), 0),
            SocketAddr::V6(v6) => Self::of_ip(IpAddr::V6(*v6.ip()), v6.port(), v6.scope_id()),
        }
    }
}

/// The local binding of a group link, as the session reads its locator. Sized by the program
/// (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_group_binding_t {
    /// The bytes of the struct the program was compiled with; set to the bytes written.
    pub struct_size: usize,
    /// The group's address and port.
    pub group: zext_link_address_t,
    /// `bind=`: the address the sending side binds; no address when the locator states none.
    pub send: zext_link_address_t,
    /// `iface=` when it names an address: the receiving side's interface, port 0; no address
    /// when it names an interface by name or is absent.
    pub receive: zext_link_address_t,
    /// `iface=` as written, pointing into the locator the program passed; NULL when absent.
    pub iface: *const c_char,
    /// The bytes `iface` names, without a terminator; 0 when absent.
    pub iface_len: usize,
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_group_binding_t {
    const BASE: usize = size_of::<Self>();
}

/// The code the door answers a refusal of the reader with: a key the build does not read
/// (`bind=`, `ttl=`, `dscp=` without `multicast-locator-keys`), which a reading by zenoh's rule
/// refuses by name, is a capability the build lacks, as `z_open` refuses the same locator; every
/// other refusal is a locator that names no group.
fn refusal_code(refused: GroupLocatorError) -> ZResult {
    let invalid = matches!(
        refused,
        GroupLocatorError::TooLong
            | GroupLocatorError::NotAGroup
            | GroupLocatorError::BadValue(_)
            | GroupLocatorError::Malformed
    );
    if invalid {
        Z_EINVAL
    } else {
        ZEXT_ERR_UNSUPPORTED
    }
}

/// The binding `locator` states, read as the session reads it, its `interface` pointing into
/// `locator`. A group of a kind other than UDP has no address to bind: `ZEXT_ERR_UNSUPPORTED`.
fn binding_of(locator: &str) -> Result<zext_group_binding_t, ZResult> {
    let rule = PairRule::OF_THE_BUILD;
    let read = parse_group_locator(locator, rule).map_err(refusal_code)?;
    let group = read.udp().ok_or(ZEXT_ERR_UNSUPPORTED)?;
    // The group keeps a copy of the endpoint; the program is pointed at `locator`'s own text,
    // which the one reader takes the interface of again.
    let iface = read_udp_endpoint(locator, rule)
        .ok()
        .and_then(|udp| udp.iface());
    let receive = iface
        .and_then(|iface| read_ip_addr(iface.as_bytes()))
        .map_or(zext_link_address_t::NONE, |ip| {
            zext_link_address_t::of_ip(ip, 0, 0)
        });
    Ok(zext_group_binding_t {
        struct_size: size_of::<zext_group_binding_t>(),
        group: zext_link_address_t::of_socket(group.group()),
        send: group
            .sends()
            .bind
            .map_or(zext_link_address_t::NONE, zext_link_address_t::of_socket),
        receive,
        iface: iface.map_or(core::ptr::null(), |iface| iface.as_ptr().cast()),
        iface_len: iface.map_or(0, str::len),
    })
}

/// Read the local binding of the group `locator` names, as the session reads it to join the
/// group on the system's sockets, into `out`, no further than its `struct_size`: the group,
/// `bind=` as the sending side's address, and `iface=` as written (`interface`, pointing into
/// `locator`, valid as long as it is) and as the receiving side's address when it names one.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL locator or out; `Z_EINVAL` for a `struct_size` under the
/// struct, nothing written; `Z_EINVAL` for a locator that is not UTF-8 or names no group the
/// session joins; `ZEXT_ERR_UNSUPPORTED` for a key the build does not read (`bind=` without
/// `multicast-locator-keys`) where it reads by zenoh's rule, and a group of another kind than UDP.
/// By zenoh-pico's rule the reading stops at such a key, as zenoh-pico's does, and what precedes
/// it is written, with no sending address. Nothing is written on a refusal.
///
/// # Safety
/// `locator` is null or a NUL-terminated string; `out` is null or holds `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_group_binding_from_locator(
    out: *mut zext_group_binding_t,
    locator: *const c_char,
) -> ZResult {
    guarded(|| {
        if locator.is_null() {
            return Z_ERR_NULL;
        }
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Ok(locator) = CStr::from_ptr(locator).to_str() else {
            return Z_EINVAL;
        };
        match binding_of(locator) {
            Ok(binding) => {
                out.put(&binding);
                Z_OK
            }
            Err(code) => code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::{Ipv4Addr, Ipv6Addr};

    fn read(locator: &CStr) -> (ZResult, zext_group_binding_t) {
        let mut out = zext_group_binding_t {
            struct_size: size_of::<zext_group_binding_t>(),
            group: zext_link_address_t::NONE,
            send: zext_link_address_t::NONE,
            receive: zext_link_address_t::NONE,
            iface: core::ptr::null(),
            iface_len: 0,
        };
        // SAFETY: a NUL-terminated locator and a whole struct.
        let code = unsafe { zext_group_binding_from_locator(&mut out, locator.as_ptr()) };
        (code, out)
    }

    fn interface(binding: &zext_group_binding_t) -> Option<&str> {
        (!binding.iface.is_null()).then(|| {
            // SAFETY: the door points into the locator the test holds, for `iface_len` bytes.
            let bytes = unsafe {
                core::slice::from_raw_parts(binding.iface.cast::<u8>(), binding.iface_len)
            };
            core::str::from_utf8(bytes).unwrap()
        })
    }

    /// The group and an interface named by name: the group's address and port, the name as
    /// written pointing into the locator, no receiving address and no sending one. Turned red by a
    /// door that reads the locator otherwise than the session joins by.
    #[test]
    fn a_group_on_a_named_interface_is_read_as_the_session_joins_it() {
        let locator = c"udp/239.7.7.7:7447#iface=lan7";
        let (code, binding) = read(locator);
        assert_eq!(code, Z_OK);
        assert_eq!(binding.struct_size, size_of::<zext_group_binding_t>());
        assert_eq!(
            binding.group,
            zext_link_address_t::of_ip(IpAddr::V4(Ipv4Addr::new(239, 7, 7, 7)), 7447, 0)
        );
        assert_eq!(binding.group.address[..4], [239, 7, 7, 7]);
        assert_eq!(binding.send, zext_link_address_t::NONE);
        assert_eq!(binding.receive, zext_link_address_t::NONE);
        assert_eq!(interface(&binding), Some("lan7"));
        let start = locator.as_ptr() as usize;
        let at = binding.iface as usize;
        assert!(
            at > start && at + binding.iface_len < start + locator.to_bytes().len() + 1,
            "the interface points into the locator"
        );
        let (code, bare) = read(c"udp/239.7.7.7:7447");
        assert_eq!(code, Z_OK);
        assert_eq!((interface(&bare), bare.iface_len), (None, 0));
    }

    /// An interface named by its address is the receiving side's address; an IPv6 group keeps its
    /// family and its scope. Turned red by a door that reads only names, or drops the scope.
    #[test]
    fn an_interface_named_by_its_address_is_the_receiving_address() {
        let (code, binding) = read(c"udp/224.0.0.224:7448#iface=192.0.2.5");
        assert_eq!(code, Z_OK);
        assert_eq!(
            binding.receive,
            zext_link_address_t::of_ip(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 5)), 0, 0)
        );
        assert_eq!(interface(&binding), Some("192.0.2.5"));
        let (code, six) = read(c"udp/[ff02::1%3]:7449");
        assert_eq!(code, Z_OK);
        assert_eq!(six.group.family, ZEXT_LINK_ADDRESS_IPV6);
        assert_eq!(
            six.group.address,
            Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1).octets()
        );
        assert_eq!((six.group.port, six.group.scope_id), (7449, 3));
    }

    /// `bind=` as the session reads it, by the build's facts: the sending side's address in a
    /// build that reads the key (`multicast-locator-keys`); without it, refused as a key the build
    /// does not carry where the build reads by zenoh's rule, which reads past a key it does not
    /// know, as `z_open` refuses the locator; and, by zenoh-pico's rule, which stops at such a key
    /// as zenoh-pico's reader does, the locator read up to it, with no sending address, as `z_open`
    /// joins it. Turned red by a door that drops the key where the build reads it, or answers
    /// otherwise than the session joins by.
    #[test]
    fn bind_is_the_sending_address_where_the_build_reads_it() {
        use wz_session_core::locator_grammar::UnknownKey;
        let locator = c"udp/239.7.7.7:7447#iface=lan7;bind=192.0.2.9:40000";
        let (code, binding) = read(locator);
        if cfg!(feature = "multicast-locator-keys") {
            assert_eq!(
                (code, binding.send),
                (
                    Z_OK,
                    zext_link_address_t::of_ip(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)), 40000, 0)
                ),
                "a build with the key reads it"
            );
        } else if matches!(PairRule::OF_THE_BUILD.unknown, UnknownKey::PassOver) {
            assert_eq!(
                code, ZEXT_ERR_UNSUPPORTED,
                "zenoh's rule refuses the key by name"
            );
        } else {
            assert_eq!(
                (code, binding.send),
                (Z_OK, zext_link_address_t::NONE),
                "zenoh-pico's rule stops at the key"
            );
            assert_eq!(
                interface(&binding),
                Some("lan7"),
                "the key before it is read"
            );
        }
    }

    /// Every refusal writes nothing: a NULL locator or out, a struct short of the base, text that
    /// is not UTF-8, a locator that names no group, a value no socket is opened with. Turned red by
    /// a door that writes before it has read the whole locator.
    #[test]
    fn a_refused_reading_writes_nothing() {
        let untouched = |locator: &CStr, code: ZResult| {
            let (answer, binding) = read(locator);
            assert_eq!(answer, code, "{locator:?}");
            assert_eq!(binding.group, zext_link_address_t::NONE, "{locator:?}");
            assert!(binding.iface.is_null(), "{locator:?}");
        };
        untouched(c"tcp/192.0.2.1:7447", Z_EINVAL);
        untouched(c"udp/192.0.2.1:7447", Z_EINVAL);
        untouched(c"udp/239.7.7.7:7447#join=192.0.2.1", Z_EINVAL);
        untouched(c"udp/239.7.7.7:\xff", Z_EINVAL);
        let mut out = read(c"udp/239.7.7.7:7447").1;
        // SAFETY: each pointer is null, or live and whole.
        unsafe {
            assert_eq!(
                zext_group_binding_from_locator(&mut out, core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_group_binding_from_locator(
                    core::ptr::null_mut(),
                    c"udp/239.7.7.7:7447".as_ptr()
                ),
                Z_ERR_NULL
            );
        }
        crate::sized::a_short_struct_is_refused_untouched(
            // SAFETY: the check's struct holds its bytes.
            |at| unsafe { zext_group_binding_from_locator(at, c"udp/239.7.7.7:7447".as_ptr()) },
            crate::result::Z_EINVAL,
        );
    }

    /// A later program's struct, longer than this build's, has this build's fields written, is
    /// told the bytes written, and keeps its bytes past them. Turned red by a door that writes
    /// past this build's struct, or leaves `struct_size` as the program set it.
    #[test]
    fn a_longer_struct_has_this_builds_fields_written() {
        #[repr(C)]
        struct Later {
            binding: zext_group_binding_t,
            past: [u8; 8],
        }
        let mut held = Later {
            binding: zext_group_binding_t {
                struct_size: size_of::<Later>(),
                group: zext_link_address_t::NONE,
                send: zext_link_address_t::NONE,
                receive: zext_link_address_t::NONE,
                iface: core::ptr::null(),
                iface_len: 0,
            },
            past: [0xA5; 8],
        };
        // SAFETY: `held` holds the `struct_size` bytes it states.
        let code = unsafe {
            zext_group_binding_from_locator(
                (&mut held as *mut Later).cast(),
                c"udp/239.7.7.7:7447".as_ptr(),
            )
        };
        assert_eq!(code, Z_OK);
        assert_eq!(held.binding.struct_size, size_of::<zext_group_binding_t>());
        assert_eq!(held.binding.group.port, 7447);
        assert_eq!(held.past, [0xA5; 8]);
    }
}
