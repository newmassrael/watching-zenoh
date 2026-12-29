// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! SipHash-2-4 of 128 bits (Aumasson and Bernstein), over bytes that come in pieces: what tells one
//! message from another by a print of a fixed size, under a key nobody who chooses the messages knows.

/// The hash of the bytes written so far ([`Self::write`]), under the key it was begun with.
pub(crate) struct Sip128 {
    state: [u64; 4],
    /// The bytes since the last whole word, from the lowest.
    word: u64,
    /// How many bytes were written.
    len: u64,
}

impl Sip128 {
    pub(crate) const fn new([low, high]: [u64; 2]) -> Self {
        Self {
            state: [
                low ^ 0x736f_6d65_7073_6575,
                high ^ 0x646f_7261_6e64_6f6d ^ 0xee,
                low ^ 0x6c79_6765_6e65_7261,
                high ^ 0x7465_6462_7974_6573,
            ],
            word: 0,
            len: 0,
        }
    }

    // Out of line: the one loop over the bytes of a message, however its fields lie.
    #[inline(never)]
    pub(crate) fn write(&mut self, mut bytes: &[u8]) {
        while self.len & 7 != 0 {
            let Some((byte, rest)) = bytes.split_first() else {
                return;
            };
            self.byte(*byte);
            bytes = rest;
        }
        while let Some((word, rest)) = bytes.split_first_chunk() {
            self.absorb(u64::from_le_bytes(*word));
            self.len = self.len.wrapping_add(8);
            bytes = rest;
        }
        bytes.iter().for_each(|byte| self.byte(*byte));
    }

    fn byte(&mut self, byte: u8) {
        self.word |= u64::from(byte).wrapping_shl((self.len as u32 & 7).wrapping_mul(8));
        self.len = self.len.wrapping_add(1);
        if self.len & 7 == 0 {
            let word = core::mem::take(&mut self.word);
            self.absorb(word);
        }
    }

    fn absorb(&mut self, word: u64) {
        self.state[3] ^= word;
        self.rounds(2);
        self.state[0] ^= word;
    }

    // Out of line: the words of a message and the two halves of its hash go through this one body.
    #[inline(never)]
    fn rounds(&mut self, rounds: u8) {
        let [mut a, mut b, mut c, mut d] = self.state;
        for _ in 0..rounds {
            a = a.wrapping_add(b);
            c = c.wrapping_add(d);
            b = b.rotate_left(13) ^ a;
            d = d.rotate_left(16) ^ c;
            a = a.rotate_left(32).wrapping_add(d);
            c = c.wrapping_add(b);
            d = d.rotate_left(21) ^ a;
            b = b.rotate_left(17) ^ c;
            c = c.rotate_left(32);
        }
        self.state = [a, b, c, d];
    }

    /// The hash, its first eight bytes first.
    pub(crate) fn finish(mut self) -> [u64; 2] {
        self.absorb(self.word | self.len.wrapping_shl(56));
        [0xee, 0xdd].map(|half| {
            // The second half is begun in another word of the state than the first.
            let [_, b, c, _] = &mut self.state;
            *(if half == 0xee { c } else { b }) ^= half;
            self.rounds(4);
            self.state.iter().fold(0, |hash, word| hash ^ word)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Sip128;

    /// The hash of the bytes 0, 1, 2... under the key 0, 1, ... 15 is the one the reference states
    /// (`vectors_sip128` of its `vectors.h`), at once and in pieces cut anywhere. Turned red by a
    /// round, a constant or a tail that is not SipHash-2-4's.
    #[test]
    fn a_hash_is_the_references_however_its_bytes_come() {
        const KEY: [u64; 2] = [0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908];
        const HASHES: [(usize, [u64; 2]); 6] = [
            (0, [0xe6a8_25ba_047f_81a3, 0x9302_55c7_1472_f66d]),
            (1, [0x44af_996b_d8c1_87da, 0x45fc_229b_1159_7634]),
            (2, [0xc75d_a4a4_8d22_7781, 0xe4ff_0af6_de8b_a3fc]),
            (8, [0x61f5_5862_baa9_623b, 0xb497_14f3_64e2_830f]),
            (15, [0x11a8_b033_9ee9_9354, 0xd9c3_cf97_0fec_087e]),
            (63, [0x4a83_502f_77d1_5051, 0x7cbd_3f97_9a06_3e50]),
        ];
        let bytes: [u8; 63] = core::array::from_fn(|at| at as u8);
        for (len, hash) in HASHES {
            for cut in 0..=len {
                let mut of = Sip128::new(KEY);
                let (head, tail) = bytes[..len].split_at(cut);
                of.write(head);
                of.write(tail);
                assert_eq!(of.finish(), hash, "{len} bytes cut at {cut}");
            }
        }
    }
}
