// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zid <-> zenoh `ZenohId` Display hex — the SSOT for rendering a
//! length-trimmed wire zid as the string zenoh prints, and parsing it back.
//!
//! FOUNDATIONAL (always-on under `alloc`, no cfg toggle): the recipe is a
//! property of the zenoh `ZenohId` type, not of any one subsystem. It was
//! first authored inside the `storage-replication` track (the digest / aligner
//! keyexprs render the replica zid through `ZenohId`'s `Display`), but the
//! admin space (`@/<zid>/<whatami>`, §5.23) and any future surface that prints a
//! zid needs the identical recipe, so it lives here and `storage_replication`
//! re-exports it (keeping every existing call site + cross-impl test intact).

use crate::text_out::TextOut;
#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

/// Normalise a (length-trimmed) `zid` to the full 16-byte little-endian array
/// uhlc's `ID` canonically holds (`[u8; 16]`, `uhlc-0.8.1/src/id.rs:58-59`;
/// `ID::to_le_bytes` returns the full `[u8; 16]`, `uhlc-0.8.2/src/id.rs`
/// @ `pub fn to_le_bytes(&self) -> [u8; Self::MAX_SIZE] {`). wz's wire /
/// `crate::sample::TimestampHint` `zid` is those LE bytes with trailing zero
/// high bytes dropped (zenoh-pico `_z_id_len`); zero-padding back to 16
/// reproduces the canonical id exactly. The SSOT zid encoding shared by the
/// newer-wins ordering key, the replication event fingerprint, and the
/// `ZenohId` Display hex below — so "which is newer", "is this the same event",
/// and "what string names this zid" all agree on the id bytes. A `zid` longer
/// than 16 (malformed input) is truncated to 16, matching uhlc's fixed id width.
pub fn zid_to_le_array(zid: &[u8]) -> [u8; 16] {
    let mut zid16 = [0u8; 16];
    for (into, byte) in zid16.iter_mut().zip(zid) {
        *into = *byte;
    }
    zid16
}

/// The canonical, length-trimmed form of a zid, written once in
/// [`crate::credential_identity`], which every profile builds, and named here
/// beside the rendering that relies on it: `zid_to_zenoh_hex` zero-pads to 16
/// bytes and so prints `[0x01]` and `[0x01, 0x00]` as the same `1`, and
/// `zenoh_hex_to_zid` returns the trimmed form.
pub use crate::credential_identity::canonical_zid;

/// Whether two byte strings name one zid.
///
/// A zid is a VALUE (the little-endian bytes of an id), not a byte string: one spelling has the
/// trailing zero bytes and another does not (`[0x01]` and `[0x01, 0x00]`), and zenoh sends the
/// trimmed one. The routing graph keeps a zid trimmed, a handshake keeps the bytes it was
/// given, so a node found through the graph and the same node met on a link are equal here and
/// unequal under `==`.
pub fn same_zid(a: &[u8], b: &[u8]) -> bool {
    canonical_zid(a) == canonical_zid(b)
}

/// Render a length-trimmed wire `zid` as the string zenoh prints for it.
///
/// zenoh fills its keyexprs via `keformat`'s `set<S: Display>` (key_expr
/// `format/mod.rs:487-493`), so the zid is rendered through its
/// [`Display`](core::fmt::Display): `ZenohId` -> `ZenohIdProto`
/// (`zenoh-protocol` `core/mod.rs:191-192`) -> uhlc `ID` Display
/// (`uhlc-0.8.1/src/id.rs:281-291`) = the **16-byte little-endian id read as a
/// `u128`, printed big-endian hex, with a single leading zero stripped**. So
/// the printed string is the zid bytes *reversed* (LE->`u128`->BE hex), NOT a
/// naive per-byte hex of the wire order. This function is the SSOT for that
/// recipe. R2956 gave `wz_routing_graph::Zid`'s `Display` a copy, because that
/// crate sits below this one; `wz-runtime-tokio`'s
/// `a_zid_displays_as_the_key_expression_renders_it` holds the two to one
/// answer.
///
/// The heap profile's form (it returns a `String`); [`write_zenoh_hex`] is the
/// same text written into a buffer the caller holds.
#[cfg(feature = "alloc")]
pub fn zid_to_zenoh_hex(zid: &[u8]) -> String {
    let mut hex = String::new();
    write_zenoh_hex(zid, &mut hex);
    hex
}

/// `zid_to_zenoh_hex` written into `out`, with no allocation of its own (fixed-memory
/// step S9c): the same string, for a node that renders a peer's zid into fixed text
/// (an admin `sessions[]` row) and has no `String` to build it in.
///
/// The recipe is the one above, `u128` printed as big-endian hex; `{:x}` prints no
/// leading zeros, which is what stripping the one pad zero of `{:02x}` leaves, so the
/// two give the same text for every id (`the_writer_prints_what_the_string_form_does`).
///
/// It writes through [`TextOut::push_hex_u128`] and not through `write!`, so the image of a node
/// that renders no other formatted text does not carry `core::fmt`; a sink that is full records
/// the refusal itself ([`crate::text_out::FixedText::overflow`]).
pub fn write_zenoh_hex(zid: &[u8], out: &mut dyn TextOut) {
    let id = u128::from_le_bytes(zid_to_le_array(zid));
    out.push_hex_u128(id);
}

/// The text zenoh-pico writes a zid as (`z_id_to_string`): the same digits as
/// [`write_zenoh_hex`]'s, always 32 of them, the leading zeros written
/// (`vendor/zenoh-pico/src/collections/string.c` @ `_z_string_convert_bytes_le`,
/// which fills its buffer from the last byte back). A zid shorter than sixteen
/// bytes is padded with zero bytes at its end, which are the text's first digits.
pub fn wide_hex(zid: &[u8]) -> [u8; 32] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = [b'0'; 32];
    let mut rest = u128::from_le_bytes(zid_to_le_array(zid));
    // Written from the last digit back, stopping after the last nonzero one, the zeros before it
    // being the buffer's own: the count is the id's, not a constant, so the loop stays one short
    // body rather than one copy per digit.
    for digit in text.iter_mut().rev() {
        if rest == 0 {
            break;
        }
        // A nibble is below sixteen, so it names one of the digits.
        *digit = DIGITS.get((rest & 0xf) as usize).copied().unwrap_or(b'0');
        rest >>= 4;
    }
    text
}

/// [`wide_hex`] written into `out`.
pub fn write_wide_hex(zid: &[u8], out: &mut dyn TextOut) {
    let text = wide_hex(zid);
    out.push_str(core::str::from_utf8(&text).unwrap_or_default());
}

/// The inverse of [`wide_hex`], as zenoh-pico's `_z_id_from_string` reads a zid
/// (`vendor/zenoh-pico/src/utils/uuid.c` @
/// `// Expect exactly ZENOH_ID_SIZE * 2 lowercase hex characters`): exactly 32
/// digits, `0`-`9` and `a`-`f` alone, the sixteen bytes of the id. Any other
/// text is `None`. The id of zero bytes is read as it is; whether it names a
/// node is the caller's question.
pub fn zid_from_wide_text(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    u128::from_str_radix(text, 16).ok().map(u128::to_le_bytes)
}

/// The inverse of [`zid_to_zenoh_hex`]: parse the lowercase hex back to the
/// length-trimmed zid bytes ([`crate::sample::TimestampHint::zid`] form), or
/// `None` if the text is not a zid a conforming implementation would accept.
///
/// R2633 — the refusals are zenoh's, and they were MEASURED against the pinned
/// zenohd rather than read off this function's model, because the model is two
/// layers deep: `ZenohIdProto::from_str`
/// (`commons/zenoh-protocol/src/core/mod.rs` @
/// `uppercase hexadecimal is not accepted`) pre-checks the case and then defers
/// to uhlc (`uhlc-0.8.1/src/id.rs` @ `Leading 0s are not valid`).
///
/// * UPPERCASE hex is refused — by zenoh, by name, before any parse.
/// * A LEADING `0` is refused, which is also how the id `0` is refused: the only
///   spellings that parse to zero start with one, so uhlc's separate non-zero
///   check is unreachable from a string and is deliberately not mirrored here.
/// * An EMPTY string is refused.
/// * Anything `u128::from_str_radix` rejects is refused: non-hex, and more than
///   32 digits (the `> 16`-byte id).
///
/// Until R2633 this was `from_str_radix` alone, so `"ABC"`, `"01"` and `"0"` all
/// parsed — three spellings a real zenohd refuses at config load. The callers
/// were parsing zids a conforming peer had RENDERED, where the difference never
/// showed; a config file is operator-written text, where it does.
///
/// ⚠ A leading `+` IS accepted, here and upstream — `from_str_radix` takes it and
/// neither zenoh nor uhlc screens it out. Measured, not assumed: a stock zenohd
/// loads `dst_zid: "+1"` and resolves it to `"1"`. Mirroring the quirk is what
/// keeps the two implementations accepting the same documents.
///
/// The heap profile's form: it returns the trimmed bytes as a `Vec`.
#[cfg(feature = "alloc")]
pub fn zenoh_hex_to_zid(hex: &str) -> Option<Vec<u8>> {
    let id = crate::credential_identity::zid_from_key_text(hex)?;
    Some(canonical_zid(&id).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_out::FixedText;
    #[cfg(feature = "alloc")]
    use alloc::vec;
    use alloc::vec::Vec;

    /// What [`write_zenoh_hex`] writes for `zid`; 32 bytes hold the widest id.
    fn written(zid: &[u8]) -> FixedText<32> {
        let mut out = FixedText::new();
        write_zenoh_hex(zid, &mut out);
        out
    }

    #[test]
    fn le_array_zero_pads_and_truncates() {
        assert_eq!(zid_to_le_array(&[0x01, 0x02]), {
            let mut a = [0u8; 16];
            a[0] = 0x01;
            a[1] = 0x02;
            a
        });
        // Over-long input is truncated to the uhlc 16-byte width.
        let long: Vec<u8> = (0..20).collect();
        assert_eq!(
            &zid_to_le_array(&long)[..],
            &(0..16).collect::<Vec<u8>>()[..]
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_renders_le_reversed_with_leading_zero_stripped() {
        // 0x01 (one wire byte) -> u128 0x0000..01 -> "1" (leading zero of the
        // even-width "01" stripped). The recipe reverses LE, not per-byte hex.
        assert_eq!(zid_to_zenoh_hex(&[0x01]), "1");
        assert_eq!(zid_to_zenoh_hex(&[0xab]), "ab");
        // Two bytes [0x01, 0x02] = LE u128 0x0201 -> "201".
        assert_eq!(zid_to_zenoh_hex(&[0x01, 0x02]), "201");
    }

    /// S9c -- the writer a node without a `String` uses, and the string form written
    /// through it, print uhlc's recipe (`{:02x}` of the id with one pad zero stripped),
    /// for every width and for the ids whose first digit is 0 after the pad.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_writer_prints_what_the_string_form_does() {
        let mut zids: Vec<Vec<u8>> = vec![vec![], vec![0x00], vec![0x0a], vec![0x10]];
        zids.extend((1..=16u8).map(|n| (1..=n).collect::<Vec<u8>>()));
        zids.push(vec![0xff; 16]);
        zids.push(vec![0x01, 0x00]);
        for zid in zids {
            let mut written = String::new();
            write_zenoh_hex(&zid, &mut written);
            assert_eq!(written, zid_to_zenoh_hex(&zid), "{zid:?}");
            let id = u128::from_le_bytes(zid_to_le_array(&zid));
            let padded = alloc::format!("{id:02x}");
            let recipe = padded.strip_prefix('0').unwrap_or(padded.as_str());
            assert_eq!(written, recipe, "{zid:?}");
        }
    }

    /// The writer every profile has prints the recipe itself: the id read as a
    /// little-endian `u128` in hex with no leading zero, so the printed digits
    /// are the wire bytes reversed, and the widest id fills 32 digits.
    #[test]
    fn the_writer_renders_le_reversed_with_no_leading_zero() {
        assert_eq!(written(&[]).finish(), Ok("0"));
        assert_eq!(written(&[0x01]).finish(), Ok("1"));
        assert_eq!(written(&[0xab]).finish(), Ok("ab"));
        assert_eq!(written(&[0x01, 0x02]).finish(), Ok("201"));
        assert_eq!(written(&[0x01, 0x02, 0x03, 0x04]).finish(), Ok("4030201"));
        assert_eq!(
            written(&[0xff; 16]).finish(),
            Ok("ffffffffffffffffffffffffffffffff")
        );
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn hex_round_trips_and_rejects_garbage() {
        for zid in [vec![0x01u8], vec![0x01, 0x02, 0x03], vec![0xff; 16]] {
            let hex = zid_to_zenoh_hex(&zid);
            assert_eq!(zenoh_hex_to_zid(&hex).as_deref(), Some(zid.as_slice()));
        }
        assert_eq!(zenoh_hex_to_zid("not-hex"), None);
    }

    /// R2633 — the three spellings a real zenohd refuses at config load, each
    /// measured against the pinned binary before this test was written:
    /// `dst_zid: "ABC"` dies with "uppercase hexadecimal is not accepted", and
    /// both `"0"` and `"01"` with "Leading 0s are not valid".
    ///
    /// Each case is a spelling `from_str_radix` ALONE accepts, which is what
    /// this function was until R2633 — so a green here is the repair, not the
    /// absence of a subject.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_spelling_a_conforming_node_refuses_is_not_a_zid() {
        assert_eq!(zenoh_hex_to_zid("ABC"), None, "uppercase");
        assert_eq!(zenoh_hex_to_zid("aBc"), None, "mixed case is uppercase too");
        assert_eq!(zenoh_hex_to_zid("0"), None, "the zero id");
        assert_eq!(zenoh_hex_to_zid("01"), None, "a leading zero");
        assert_eq!(zenoh_hex_to_zid(""), None, "empty");
        assert_eq!(zenoh_hex_to_zid(&"f".repeat(33)), None, "> 16 bytes");
        // The canonical spelling of the same ids still parses, so the refusals
        // above narrow the input alphabet without losing any real zid.
        assert_eq!(zenoh_hex_to_zid("abc").as_deref(), Some(&[0xbc, 0x0a][..]));
        assert_eq!(zenoh_hex_to_zid("1").as_deref(), Some(&[0x01][..]));
    }

    /// A leading `+` is accepted HERE because it is accepted THERE: a stock
    /// zenohd loads `dst_zid: "+1"` and resolves it to `"1"` (measured). The
    /// case is pinned so a later tightening cannot quietly make wz refuse a
    /// document upstream takes.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_plus_prefix_parses_because_upstream_takes_it() {
        assert_eq!(zenoh_hex_to_zid("+1").as_deref(), Some(&[0x01][..]));
    }

    /// The canonical form drops trailing ZERO bytes and only those.
    ///
    /// Judged against the printed spelling, which is what makes two spellings of
    /// a zid "the same": `[0x01]` and `[0x01, 0x00, 0x00]` render as one string,
    /// so they must canonicalise to one slice. A zero in the MIDDLE is a digit
    /// and stays, and a leading zero byte is not trailing.
    #[test]
    fn the_canonical_zid_drops_trailing_zero_bytes_and_nothing_else() {
        assert_eq!(canonical_zid(&[0x01, 0x00, 0x00]), &[0x01][..]);
        assert_eq!(
            canonical_zid(&[0x01, 0x00, 0x02, 0x00]),
            &[0x01, 0x00, 0x02][..]
        );
        assert_eq!(canonical_zid(&[0x00, 0x05]), &[0x00, 0x05][..]);
        assert_eq!(canonical_zid(&[0x07]), &[0x07][..]);
        assert_eq!(canonical_zid(&[]), &[] as &[u8]);
        assert_eq!(canonical_zid(&[0x00, 0x00]), &[] as &[u8]);
        for zid in [
            &[0x01u8][..],
            &[0x01, 0x00, 0x00][..],
            &[0x01, 0x00, 0x02, 0x00][..],
            &[0x00, 0x05][..],
        ] {
            assert_eq!(
                written(zid).finish(),
                written(canonical_zid(zid)).finish(),
                "a spelling and its canonical form must print alike: {zid:?}"
            );
        }
    }

    /// Two spellings of one zid are one zid, and two zids are not one because they share a
    /// prefix: a random zid whose last byte is zero (one in 256) is what makes the difference.
    #[test]
    fn two_spellings_of_one_zid_are_the_same_zid() {
        assert!(same_zid(&[0x01, 0x02, 0x03], &[0x01, 0x02, 0x03, 0x00]));
        assert!(same_zid(&[0x01, 0x02, 0x03, 0x00], &[0x01, 0x02, 0x03]));
        assert!(same_zid(&[0x01], &[0x01]));
        assert!(
            !same_zid(&[0x01, 0x02, 0x03], &[0x01, 0x02, 0x04, 0x00]),
            "a different id with a zero tail is a different id"
        );
        assert!(
            !same_zid(&[0x01, 0x00, 0x02], &[0x01, 0x02]),
            "a zero in the middle is a digit"
        );
        assert!(!same_zid(&[0x01, 0x02], &[0x01]), "a prefix is not the id");
    }

    /// A zid whose wire bytes are NOT a palindrome, so the per-byte
    /// wire spelling and zenoh's spelling differ.
    ///
    /// The fixtures a downstream consumer used (`0a0a0a0a`, `0b0b0b0b`) read the
    /// same forwards and reversed, so a renderer that got the order wrong passed
    /// every test written with them. This one cannot: `01 02 03 04` is `4030201`
    /// in zenoh's spelling and `01020304` per byte, and the parse must take the
    /// former to the wire bytes and refuse the latter's leading zero.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_zid_that_is_not_a_palindrome_prints_reversed_and_parses_back() {
        let wire = [0x01u8, 0x02, 0x03, 0x04];
        assert_eq!(zid_to_zenoh_hex(&wire), "4030201");
        assert_ne!(
            zid_to_zenoh_hex(&wire),
            "01020304",
            "not the per-byte wire order"
        );
        assert_eq!(zenoh_hex_to_zid("4030201").as_deref(), Some(&wire[..]));
        assert_eq!(zenoh_hex_to_zid("01020304"), None, "a leading 0 is refused");
    }

    /// zenoh-pico's text: 32 digits whatever the id, the leading zeros written, the bytes
    /// reversed; read back only from exactly that text. Turned red by a writer that drops the
    /// leading zeros (zenoh's), or a reader that takes another length, uppercase or a sign.
    #[test]
    fn the_wide_text_is_32_digits_and_only_that_text_reads_back() {
        let short = [0x01, 0xab];
        let text = wide_hex(&short);
        assert_eq!(&text, b"0000000000000000000000000000ab01");
        let mut written = FixedText::<32>::new();
        write_wide_hex(&short, &mut written);
        assert_eq!(written.prefix(), "0000000000000000000000000000ab01");
        let mut padded = [0u8; 16];
        padded[..2].copy_from_slice(&short);
        assert_eq!(
            zid_from_wide_text("0000000000000000000000000000ab01"),
            Some(padded)
        );
        let full: [u8; 16] = core::array::from_fn(|at| at as u8 + 0x10);
        let text = wide_hex(&full);
        assert_eq!(
            zid_from_wide_text(core::str::from_utf8(&text).unwrap()),
            Some(full)
        );
        assert_eq!(
            zid_from_wide_text("00000000000000000000000000000000"),
            Some([0u8; 16])
        );
        for refused in [
            "ab01",
            "000000000000000000000000000ab01",
            "00000000000000000000000000000ab01",
            "0000000000000000000000000000AB01",
            "+000000000000000000000000000ab01",
            "000000000000000000000000000xab01",
        ] {
            assert_eq!(zid_from_wide_text(refused), None, "{refused}");
        }
    }
}
