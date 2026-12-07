// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sample packet protection of RFC 9001 appendix A, for whoever fills [`Crypto`]: a library
//! holds if what this crate derives, seals and opens over it is what the appendix prints.
//!
//! The values are the appendix's, digit for digit. Its last sample (A.5) is a packet of a suite
//! this crate does not carry, but its secret is one of SHA-256, so what it derives by labels
//! alone is held here too.

use crate::crypto::{Crypto, Secret, IV_LEN, TAG_LEN};
use crate::keys::{header_key, initial_secrets, next_secret, packet_keys};
use crate::protect::{nonce, open, retry_tag, seal, unmask};

/// The bytes a text of hexadecimal digits states, whatever blanks it holds. A text that is not
/// `N` bytes of digits does not build.
const fn hex<const N: usize>(text: &str) -> [u8; N] {
    let text = text.as_bytes();
    let mut bytes = [0u8; N];
    let mut digits = 0;
    let mut at = 0;
    while at < text.len() {
        let digit = match text[at] {
            b'0'..=b'9' => text[at] - b'0',
            b'a'..=b'f' => text[at] - b'a' + 10,
            b' ' | b'\n' => {
                at += 1;
                continue;
            }
            _ => panic!("not a hexadecimal digit"),
        };
        assert!(digits < 2 * N, "more digits than the bytes stated");
        bytes[digits / 2] = (bytes[digits / 2] << 4) | digit;
        digits += 1;
        at += 1;
    }
    assert!(digits == 2 * N, "fewer digits than the bytes stated");
    bytes
}

/// A header and a payload as one packet of `N` bytes not yet protected: PADDING frames, which
/// are zeros, behind the payload, and the room of the tag last.
const fn unprotected<const N: usize>(header: &[u8], payload: &[u8]) -> [u8; N] {
    assert!(header.len() + payload.len() + TAG_LEN <= N);
    let mut packet = [0u8; N];
    let mut at = 0;
    while at < header.len() {
        packet[at] = header[at];
        at += 1;
    }
    while at < header.len() + payload.len() {
        packet[at] = payload[at - header.len()];
        at += 1;
    }
    packet
}

/// The destination connection id of the appendix's connection.
pub(crate) const DESTINATION: [u8; 8] = hex("8394c8f03e515708");

/// A.1: the secrets Initial packets are under.
const DIALER_SECRET: Secret =
    hex("c00cf151ca5be075ed0ebfb5c80323c42d6b7db67881289af4008f1f6c357aea");
const LISTENER_SECRET: Secret =
    hex("3c199828fd139efd216c155ad844cc81fb82fa8d7446fa7d78be803acdda951b");

/// Where the packet number begins in the header of either Initial packet below.
const NUMBER_AT: usize = 18;

/// A.2: the header of the dialer's Initial packet, its number 2 on four bytes.
const DIALER_HEADER: [u8; 22] = hex("c300000001088394c8f03e5157080000449e00000002");
/// A.2: the CRYPTO frame the packet carries.
const DIALER_FRAME: [u8; 245] = hex(
    "060040f1010000ed0303ebf8fa56f129 39b9584a3896472ec40bb863cfd3e868 \
     04fe3a47f06a2b69484c000004130113 02010000c000000010000e00000b6578 \
     616d706c652e636f6dff01000100000a 00080006001d00170018001000070005 \
     04616c706e0005000501000000000033 00260024001d00209370b2c9caa47fba \
     baf4559fedba753de171fa71f50f1ce1 5d43e994ec74d748002b000302030400 \
     0d0010000e0403050306030203080408 050806002d00020101001c0002400100 \
     3900320408ffffffffffffffff050480 00ffff07048000ffff08011001048000 \
     75300901100f088394c8f03e51570806 048000ffff",
);
/// A.2: the packet before its protection, padded to the 1162 bytes of payload the appendix
/// states.
static DIALER_UNPROTECTED: [u8; 1200] = unprotected(&DIALER_HEADER, &DIALER_FRAME);
/// A.2: the protected packet.
static DIALER_PACKET: [u8; 1200] = hex(
    "c000000001088394c8f03e5157080000 449e7b9aec34d1b1c98dd7689fb8ec11 \
     d242b123dc9bd8bab936b47d92ec356c 0bab7df5976d27cd449f63300099f399 \
     1c260ec4c60d17b31f8429157bb35a12 82a643a8d2262cad67500cadb8e7378c \
     8eb7539ec4d4905fed1bee1fc8aafba1 7c750e2c7ace01e6005f80fcb7df6212 \
     30c83711b39343fa028cea7f7fb5ff89 eac2308249a02252155e2347b63d58c5 \
     457afd84d05dfffdb20392844ae81215 4682e9cf012f9021a6f0be17ddd0c208 \
     4dce25ff9b06cde535d0f920a2db1bf3 62c23e596d11a4f5a6cf3948838a3aec \
     4e15daf8500a6ef69ec4e3feb6b1d98e 610ac8b7ec3faf6ad760b7bad1db4ba3 \
     485e8a94dc250ae3fdb41ed15fb6a8e5 eba0fc3dd60bc8e30c5c4287e53805db \
     059ae0648db2f64264ed5e39be2e20d8 2df566da8dd5998ccabdae053060ae6c \
     7b4378e846d29f37ed7b4ea9ec5d82e7 961b7f25a9323851f681d582363aa5f8 \
     9937f5a67258bf63ad6f1a0b1d96dbd4 faddfcefc5266ba6611722395c906556 \
     be52afe3f565636ad1b17d508b73d874 3eeb524be22b3dcbc2c7468d54119c74 \
     68449a13d8e3b95811a198f3491de3e7 fe942b330407abf82a4ed7c1b311663a \
     c69890f4157015853d91e923037c227a 33cdd5ec281ca3f79c44546b9d90ca00 \
     f064c99e3dd97911d39fe9c5d0b23a22 9a234cb36186c4819e8b9c5927726632 \
     291d6a418211cc2962e20fe47feb3edf 330f2c603a9d48c0fcb5699dbfe58964 \
     25c5bac4aee82e57a85aaf4e2513e4f0 5796b07ba2ee47d80506f8d2c25e50fd \
     14de71e6c418559302f939b0e1abd576 f279c4b2e0feb85c1f28ff18f58891ff \
     ef132eef2fa09346aee33c28eb130ff2 8f5b766953334113211996d20011a198 \
     e3fc433f9f2541010ae17c1bf202580f 6047472fb36857fe843b19f5984009dd \
     c324044e847a4f4a0ab34f719595de37 252d6235365e9b84392b061085349d73 \
     203a4a13e96f5432ec0fd4a1ee65accd d5e3904df54c1da510b0ff20dcc0c77f \
     cb2c0e0eb605cb0504db87632cf3d8b4 dae6e705769d1de354270123cb11450e \
     fc60ac47683d7b8d0f811365565fd98c 4c8eb936bcab8d069fc33bd801b03ade \
     a2e1fbc5aa463d08ca19896d2bf59a07 1b851e6c239052172f296bfb5e724047 \
     90a2181014f3b94a4e97d117b4381303 68cc39dbb2d198065ae3986547926cd2 \
     162f40a29f0c3c8745c0f50fba3852e5 66d44575c29d39a03f0cda721984b6f4 \
     40591f355e12d439ff150aab7613499d bd49adabc8676eef023b15b65bfc5ca0 \
     6948109f23f350db82123535eb8a7433 bdabcb909271a6ecbcb58b936a88cd4e \
     8f2e6ff5800175f113253d8fa9ca8885 c2f552e657dc603f252e1a8e308f76f0 \
     be79e2fb8f5d5fbbe2e30ecadd220723 c8c0aea8078cdfcb3868263ff8f09400 \
     54da48781893a7e49ad5aff4af300cd8 04a6b6279ab3ff3afb64491c85194aab \
     760d58a606654f9f4400e8b38591356f bf6425aca26dc85244259ff2b19c41b9 \
     f96f3ca9ec1dde434da7d2d392b905dd f3d1f9af93d1af5950bd493f5aa731b4 \
     056df31bd267b6b90a079831aaf579be 0a39013137aac6d404f518cfd4684064 \
     7e78bfe706ca4cf5e9c5453e9f7cfd2b 8b4c8d169a44e55c88d4a9a7f9474241 \
     e221af44860018ab0856972e194cd934",
);

/// A.3: the header of the listener's Initial packet, its number 1 on two bytes.
const LISTENER_HEADER: [u8; 20] = hex("c1000000010008f067a5502a4262b50040750001");
/// A.3: its payload.
const LISTENER_PAYLOAD: [u8; 99] = hex(
    "02000000000600405a020000560303ee fce7f7b37ba1d1632e96677825ddf739 \
     88cfc79825df566dc5430b9a045a1200 130100002e00330024001d00209d3c94 \
     0d89690b84d08a60993c144eca684d10 81287c834d5311bcf32bb9da1a002b00 \
     020304",
);
static LISTENER_UNPROTECTED: [u8; 135] = unprotected(&LISTENER_HEADER, &LISTENER_PAYLOAD);
/// A.3: the protected packet.
static LISTENER_PACKET: [u8; 135] = hex(
    "cf000000010008f067a5502a4262b500 4075c0d95a482cd0991cd25b0aac406a \
     5816b6394100f37a1c69797554780bb3 8cc5a99f5ede4cf73c3ec2493a1839b3 \
     dbcba3f6ea46c5b7684df3548e7ddeb9 c3bf9c73cc3f3bded74b562bfb19fb84 \
     022f8ef4cdd93795d77d06edbb7aaf2f 58891850abbdca3d20398c276456cbc4 \
     2158407dd074ee",
);

/// A.4: a Retry packet that answers the Initial packet of A.2, its tag the last sixteen bytes.
const RETRY_PACKET: [u8; 36] = hex(
    "ff000000010008f067a5502a4262b574 6f6b656e04a265ba2eff4d829058fb3f \
     0f2496ba",
);

/// A.5: a traffic secret, with its IV, the secret of the key phase after it, and the nonce of
/// packet number 654360564.
const TRAFFIC_SECRET: Secret =
    hex("9ac312a7f877468ebe69422748ad00a15443f18203a07d6060f688f30f21632b");
const TRAFFIC_IV: [u8; IV_LEN] = hex("e0459b3474bdd0e44a41c144");
const NEXT_SECRET: Secret = hex("1223504755036d556342ee9361d253421a826c9ecdf3c7148684b36b714881f9");
const PACKET_NUMBER: u64 = 654_360_564;
const NONCE: [u8; IV_LEN] = hex("e0459b3474bdd0e46d417eb0");

/// Holds `crypto` to the appendix.
///
/// # Panics
///
/// On the first value that is not the appendix's, naming its section, and on a call the library
/// refuses.
pub(crate) fn rfc9001<C: Crypto>(crypto: &C) {
    let secrets = initial_secrets(crypto, &DESTINATION).expect("A.1: the Initial secrets");
    assert!(
        secrets.dialer == DIALER_SECRET,
        "A.1: the dialer's Initial secret"
    );
    assert!(
        secrets.listener == LISTENER_SECRET,
        "A.1: the listener's Initial secret"
    );

    let mut room = [0u8; 1200];
    let dialer = Sample {
        section: "A.2",
        unprotected: &DIALER_UNPROTECTED,
        packet: &DIALER_PACKET,
        packet_number: 2,
    };
    dialer.holds(crypto, &secrets.dialer, &mut room);
    let listener = Sample {
        section: "A.3",
        unprotected: &LISTENER_UNPROTECTED,
        packet: &LISTENER_PACKET,
        packet_number: 1,
    };
    listener.holds(crypto, &secrets.listener, &mut room);

    let retry_packet = RETRY_PACKET;
    let (retry, tag) = retry_packet.split_at(retry_packet.len() - TAG_LEN);
    let mut pseudo_packet = [0u8; 1 + DESTINATION.len() + RETRY_PACKET.len() - TAG_LEN];
    pseudo_packet[0] = DESTINATION.len() as u8;
    pseudo_packet[1..=DESTINATION.len()].copy_from_slice(&DESTINATION);
    pseudo_packet[1 + DESTINATION.len()..].copy_from_slice(retry);
    let made = retry_tag(crypto, &pseudo_packet).expect("A.4: the Retry tag");
    assert!(made == tag, "A.4: the Retry tag");

    let keys = packet_keys(crypto, &TRAFFIC_SECRET).expect("A.5: the packet key");
    assert!(keys.iv == TRAFFIC_IV, "A.5: the IV");
    let next = next_secret(crypto, &TRAFFIC_SECRET).expect("A.5: the next secret");
    assert!(next == NEXT_SECRET, "A.5: the secret of the next key phase");
    assert!(nonce(&keys.iv, PACKET_NUMBER) == NONCE, "A.5: the nonce");
}

/// One protected packet of the appendix, with what it was made of.
struct Sample {
    section: &'static str,
    unprotected: &'static [u8],
    packet: &'static [u8],
    packet_number: u64,
}

impl Sample {
    /// The packet sealed here is the appendix's, and the appendix's opens here to what it was
    /// made of.
    fn holds<C: Crypto>(&self, crypto: &C, secret: &Secret, room: &mut [u8]) {
        let section = self.section;
        let keys = packet_keys(crypto, secret).expect("the packet key");
        let header = header_key(crypto, secret).expect("the header key");
        let packet = &mut room[..self.packet.len()];

        packet.copy_from_slice(self.unprotected);
        let sealed = seal(
            crypto,
            &keys,
            &header,
            packet,
            NUMBER_AT,
            self.packet_number,
        );
        assert!(sealed.is_ok(), "{section}: the packet is sealed");
        assert!(packet == self.packet, "{section}: the packet as sealed");

        let unmasked = unmask(crypto, &header, packet, NUMBER_AT);
        let Ok(unmasked) = unmasked else {
            panic!("{section}: the header is unmasked");
        };
        assert!(
            unmasked.first == self.unprotected[0]
                && u64::from(unmasked.truncated) == self.packet_number,
            "{section}: the header as unmasked"
        );
        let opened = open(
            crypto,
            &keys,
            packet,
            unmasked.payload_at,
            self.packet_number,
        );
        let plain = self.unprotected.len() - TAG_LEN;
        assert!(
            opened == Ok(plain - unmasked.payload_at),
            "{section}: the packet is opened"
        );
        assert!(
            packet[..plain] == self.unprotected[..plain],
            "{section}: the packet as opened"
        );
    }
}
