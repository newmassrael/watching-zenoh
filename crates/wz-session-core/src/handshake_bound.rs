// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The most bytes one handshake message takes on the wire, counted from the codec of each field.
//!
//! A link holds its handshake in the buffers it holds its batches in, and the handshake comes
//! before any batch is negotiated: each Init and Open is one batch of its own length, whatever the
//! two sides later agree on. zenoh frames the handshake in a batch of the link's MTU
//! (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `let mtu = link.get_mtu();`) and
//! reconfigures the link to the negotiated batch once it is done
//! (`io/zenoh-transport/src/unicast/establishment/accept.rs` @ `mtu: state.transport.batch_size,`).
//! A buffer that holds batches of a small negotiated size alone cannot carry the InitAck and its
//! cookie, so a link's buffers are at least these bytes, held apart from the batch it advertises.
//!
//! Each message is counted at the widest each field of zenoh 1.10.2's codec writes, with every
//! extension that release states on it present at once, so a peer of that release sends nothing
//! longer, and this node sends a subset of it. A VLE is counted at the widest of its type
//! (`commons/zenoh-codec/src/core/zint.rs` @ `const VLE_LEN_MAX: usize = vle_len(u64::MAX);`).
//! The cookie is the one a session of fixed storage keeps, `HANDSHAKE_COOKIE_BYTES`: a longer one
//! is refused where it is read, so no message this bound leaves out is one a session would take.
//!
//! The authentication extension is left out of these constants: its bytes are the credentials a
//! deployment configures, a user name and an RSA key of the size it chose, which no codec bounds.
//! A session counts it from its own credentials when it opens ([`AuthChains`]), each method
//! stating what its sub-extension adds to each message, and holds its links' buffers at the
//! widest message with it ([`AuthChains::widest_message`]).

use wz_codecs::vle::{zint_len, VLE_LEN};

use crate::caps::HANDSHAKE_COOKIE_BYTES;
use crate::extregion::MAX_REGION_NAME_LEN;
use crate::session_zid::ZID_MAX;

/// An extension of no body: its header alone.
const UNIT: usize = 1;

/// An extension of a `u64` body at its widest.
const Z64: usize = 1 + VLE_LEN;

/// An extension of a body of `body` bytes: its header, the body's length and the body.
const fn zbuf(body: usize) -> usize {
    // Saturating: a bound that cannot be counted holds no buffer.
    1usize
        .saturating_add(zint_len(body as u64))
        .saturating_add(body)
}

/// A slice of `len` bytes inside a body: its length and its bytes.
const fn slice(len: usize) -> usize {
    zint_len(len as u64).saturating_add(len)
}

/// A `u32` at its widest.
const U32: usize = zint_len(u32::MAX as u64);

/// A `u16` at its widest.
const U16: usize = zint_len(u16::MAX as u64);

/// The cookie an InitAck carries and an OpenSyn echoes, behind its length
/// (`commons/zenoh-codec/src/transport/init.rs` @ `let zodec = Zenoh080Bounded::<BatchSize>::new();`).
const COOKIE: usize = slice(HANDSHAKE_COOKIE_BYTES);

/// An Init up to its cookie: the header, the version, the byte of the whatami and the zid's
/// length, the widest zid, the resolution and the batch size, two bytes of their own
/// (`commons/zenoh-codec/src/transport/init.rs` @ `self.write(&mut *writer, batch_size.to_le_bytes())?;`).
const INIT_HEAD: usize = 1 + 1 + 1 + ZID_MAX + 1 + 2;

/// An Open up to its cookie: the header, the lease in milliseconds as a `u64`
/// (`commons/zenoh-codec/src/transport/open.rs` @ `self.write(&mut *writer, lease.as_millis() as u64)?;`)
/// and the initial sequence number, a `u32`
/// (`commons/zenoh-protocol/src/transport/mod.rs` @ `pub type TransportSn = u32;`).
const OPEN_HEAD: usize = 1 + VLE_LEN + U32;

/// A multilink public key: an RSA key of 512 bits
/// (`io/zenoh-transport/src/unicast/establishment/ext/multilink.rs` @ `const KEY_SIZE: usize = 512;`),
/// its modulus and its exponent, 65537, each as the bytes of the number
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `self.write(&mut *writer, x.n().to_bytes_le().as_slice())?;`).
const MULTILINK_KEY: usize = slice(512 / 8) + slice(3);

/// A nonce encrypted with a multilink key, one block of the key
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/pubkey.rs` @ `self.write(&mut *writer, x.nonce_encrypted_with_alice_pubkey.as_slice())?;`).
const MULTILINK_NONCE: usize = slice(512 / 8);

/// The shared-memory counters of the eight priorities, each a `u16`, behind their flag
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/handoff.rs` @ `self.write(&mut *writer, &1u8)?;`,
/// `io/zenoh-transport/src/common/shm/handoff.rs` @ `per_prio_objects: [T; Priority::NUM],`).
const SHM_COUNTERS: usize = 1 + 8 * U16;

/// The extensions every Init may carry beside its shared memory and multilink: QoS and QoSLink,
/// low latency, compression, the patch level and the region name
/// (`commons/zenoh-protocol/src/transport/init.rs` @ `pub type RegionName = zextzbuf!(0x8, false);`,
/// `commons/zenoh-protocol/src/core/region.rs` @ `pub const MAX_LEN: usize = 32;`).
const INIT_EXTENSIONS: usize =
    UNIT + Z64 + UNIT + UNIT + Z64 + zbuf(MAX_REGION_NAME_LEN) + INIT_DICTIONARY + LINK_TAG;

/// The tag of a datagram link a wz node may say on each of the four, in a build that reads it
/// (`crate::link_tag`): wz's own, on no message of the release.
const LINK_TAG: usize = if cfg!(feature = "datagram-close-tag") {
    UNIT + U32
} else {
    0
};

/// The digest of the key-id dictionary a wz node announces beside them, in a build that reads it
/// (`crate::extkeytable`): wz's own, on no Init of the release.
const INIT_DICTIONARY: usize = if cfg!(feature = "shared-key-ids") {
    Z64
} else {
    0
};

/// The extensions every Open may carry beside its shared memory and multilink: QoS, low latency,
/// compression and the remote bound
/// (`commons/zenoh-protocol/src/transport/open.rs` @ `pub type RemoteBound = zextz64!(0x7, false);`).
const OPEN_EXTENSIONS: usize = UNIT + UNIT + UNIT + Z64 + LINK_TAG;

/// The widest InitSyn: its shared-memory segment, a `u32`, and the multilink key.
pub const INIT_SYN_MAX_BYTES: usize = INIT_HEAD + INIT_EXTENSIONS + zbuf(U32) + zbuf(MULTILINK_KEY);

/// The widest InitAck: the cookie, a challenge and a segment of shared memory
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @ `self.write(&mut *writer, x.alice_challenge)?;`),
/// and the multilink key with the nonce encrypted with the peer's.
pub const INIT_ACK_MAX_BYTES: usize = INIT_HEAD
    + COOKIE
    + INIT_EXTENSIONS
    + zbuf(VLE_LEN + U32)
    + zbuf(MULTILINK_KEY + MULTILINK_NONCE);

/// The widest OpenSyn: the cookie echoed, a challenge and the counters of shared memory
/// (`io/zenoh-transport/src/unicast/establishment/ext/shm/auth.rs` @ `self.write(&mut *writer, &x.alice_counters)?;`),
/// and the nonce encrypted with the peer's multilink key.
pub const OPEN_SYN_MAX_BYTES: usize =
    OPEN_HEAD + COOKIE + OPEN_EXTENSIONS + zbuf(VLE_LEN + SHM_COUNTERS) + zbuf(MULTILINK_NONCE);

/// The widest OpenAck: the counters of shared memory and the multilink acknowledgement, a unit.
pub const OPEN_ACK_MAX_BYTES: usize = OPEN_HEAD + OPEN_EXTENSIONS + zbuf(SHM_COUNTERS) + UNIT;

/// The most bytes one handshake message takes: the widest of the four.
pub const HANDSHAKE_MESSAGE_MAX_BYTES: usize = widest(
    widest(INIT_SYN_MAX_BYTES, INIT_ACK_MAX_BYTES),
    widest(OPEN_SYN_MAX_BYTES, OPEN_ACK_MAX_BYTES),
);

/// A sub-extension of the authentication extension with no body, a method's marker.
pub const AUTH_UNIT_BYTES: usize = UNIT;

/// A sub-extension of the authentication extension holding a `u64` at its widest, a challenge.
pub const AUTH_Z64_BYTES: usize = Z64;

/// A sub-extension of the authentication extension holding a body of `body` bytes.
pub const fn auth_zbuf_bytes(body: usize) -> usize {
    zbuf(body)
}

/// A slice of `len` bytes inside a sub-extension's body: its length and its bytes, as a method
/// writes a user name, a digest, a key's number or a ciphertext.
pub const fn slice_bytes(len: usize) -> usize {
    slice(len)
}

/// The bytes the sub-extensions of a session's authentication methods take in the chain of the
/// authentication extension of each handshake message, the widest a link of the session sends or
/// reads: the extension wraps the chain in a body of its own
/// (`io/zenoh-transport/src/unicast/establishment/ext/auth/mod.rs` @
/// `let output = (!buff.is_empty()).then_some(init::ext::Auth::new(buff.into()));`), and a message
/// whose chain is empty carries none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuthChains {
    /// The chain of the InitSyn.
    pub init_syn: usize,
    /// The chain of the InitAck.
    pub init_ack: usize,
    /// The chain of the OpenSyn.
    pub open_syn: usize,
    /// The chain of the OpenAck.
    pub open_ack: usize,
}

impl AuthChains {
    /// No method: no message carries the extension.
    pub const NONE: Self = Self {
        init_syn: 0,
        init_ack: 0,
        open_syn: 0,
        open_ack: 0,
    };

    /// These methods' sub-extensions and `other`'s in one chain of each message.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self {
            init_syn: self.init_syn.saturating_add(other.init_syn),
            init_ack: self.init_ack.saturating_add(other.init_ack),
            open_syn: self.open_syn.saturating_add(other.open_syn),
            open_ack: self.open_ack.saturating_add(other.open_ack),
        }
    }

    /// The most bytes one handshake message takes with these chains: each message at its widest
    /// with its own extension, the widest of the four.
    pub const fn widest_message(self) -> usize {
        widest(
            widest(
                with_auth(INIT_SYN_MAX_BYTES, self.init_syn),
                with_auth(INIT_ACK_MAX_BYTES, self.init_ack),
            ),
            widest(
                with_auth(OPEN_SYN_MAX_BYTES, self.open_syn),
                with_auth(OPEN_ACK_MAX_BYTES, self.open_ack),
            ),
        )
    }
}

/// A message of `message` bytes with an authentication extension around a chain of `chain` bytes.
const fn with_auth(message: usize, chain: usize) -> usize {
    if chain == 0 {
        message
    } else {
        message.saturating_add(zbuf(chain))
    }
}

const fn widest(a: usize, b: usize) -> usize {
    if a > b {
        a
    } else {
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of each message at the cookie a session keeps by default, counted by hand from
    /// the codec of each field; the derivation in code is the same sum. Turned red by a part
    /// counted at another width, or an extension of a message left out or counted twice.
    #[test]
    fn each_message_is_the_sum_of_its_widest_fields() {
        assert_eq!((UNIT, Z64, U32, U16), (1, 10, 5, 3));
        assert_eq!(INIT_HEAD, 22);
        assert_eq!(MULTILINK_KEY, 69, "modulus 1 + 64, exponent 1 + 3");
        assert_eq!(
            zbuf(MULTILINK_KEY + MULTILINK_NONCE),
            137,
            "a body of 134, two length bytes"
        );
        assert_eq!(SHM_COUNTERS, 25);
        let own = if cfg!(feature = "shared-key-ids") {
            10
        } else {
            0
        };
        let tag = if cfg!(feature = "datagram-close-tag") {
            6
        } else {
            0
        };
        let own = own + tag;
        assert_eq!(INIT_EXTENSIONS, 1 + 10 + 1 + 1 + 10 + 34 + own);
        assert_eq!(OPEN_EXTENSIONS, 13 + tag);
        assert_eq!(INIT_SYN_MAX_BYTES, 22 + 57 + own + 7 + 71);
        assert_eq!(
            INIT_ACK_MAX_BYTES,
            22 + COOKIE + 57 + own + 16 + 137,
            "the InitAck carries the cookie and the widest extensions"
        );
        assert_eq!(OPEN_SYN_MAX_BYTES, 15 + COOKIE + 13 + tag + 36 + 67);
        assert_eq!(OPEN_ACK_MAX_BYTES, 15 + 13 + tag + 27 + 1);
        assert_eq!(HANDSHAKE_MESSAGE_MAX_BYTES, INIT_ACK_MAX_BYTES);
        assert_eq!(
            slice(176),
            178,
            "the default cookie behind its two length bytes"
        );
    }

    /// No method leaves every message as the build counts it; a chain adds its extension, a
    /// header, the chain's length and the chain, to its own message alone, and two methods' chains
    /// are one chain of their sum. Turned red by a message counted with a chain it does not carry,
    /// an extension counted without its header or length, or an empty chain counted as one.
    #[test]
    fn a_chain_adds_its_extension_to_its_own_message_alone() {
        assert_eq!(
            AuthChains::NONE.widest_message(),
            HANDSHAKE_MESSAGE_MAX_BYTES,
            "CONTROL: no method"
        );
        let open_syn = AuthChains {
            open_syn: 200,
            ..AuthChains::NONE
        };
        assert_eq!(
            open_syn.widest_message(),
            widest(INIT_ACK_MAX_BYTES, OPEN_SYN_MAX_BYTES + 1 + 2 + 200)
        );
        let init_ack = AuthChains {
            init_ack: AUTH_Z64_BYTES,
            ..AuthChains::NONE
        };
        assert_eq!(init_ack.widest_message(), INIT_ACK_MAX_BYTES + 1 + 1 + 10);
        assert_eq!(
            open_syn.and(init_ack),
            AuthChains {
                init_ack: AUTH_Z64_BYTES,
                open_syn: 200,
                ..AuthChains::NONE
            }
        );
        assert_eq!(open_syn.and(open_syn).open_syn, 400);
        assert_eq!(
            (auth_zbuf_bytes(127), auth_zbuf_bytes(128), slice_bytes(32)),
            (129, 131, 33)
        );
    }
}
