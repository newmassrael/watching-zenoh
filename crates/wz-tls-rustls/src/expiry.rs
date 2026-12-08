// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a certificate chain expires: the least `notAfter` of the certificates a peer presented,
//! which is when a link told to close at its peer's expiry closes
//! (`transport/link/tls/close_link_on_expiration`), as upstream zenoh reads it
//! (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `fn get_cert_chain_expiration(`).
//!
//! rustls verifies a chain's dates and hands none of them out, so the date is read off each
//! certificate's encoding here: the walk to `validity` passes four elements and reads one time,
//! in place, with no memory taken.

use rustls::pki_types::CertificateDer;

use crate::RustlsError;

const INTEGER: u8 = 0x02;
const UTC_TIME: u8 = 0x17;
const GENERALIZED_TIME: u8 = 0x18;
const SEQUENCE: u8 = 0x30;
/// `version`, the one field of a certificate before `validity` that may be absent: context tag
/// 0, constructed.
const VERSION: u8 = 0xa0;

/// The first instant, in seconds since the Unix epoch, at which a certificate of `chain` is no
/// longer valid: `None` for a chain of none, and a certificate whose `notAfter` cannot be read is
/// [`RustlsError::Certificate`], whichever of the chain it is, as upstream refuses a chain it
/// cannot parse. What a session of this crate answers of its peer's chain
/// (`SealedChannel::peer_chain_expiry`), and what a QUIC connection reads of the chain its own
/// handshake hands it.
pub fn chain_expiry(chain: &[CertificateDer<'_>]) -> Result<Option<u64>, RustlsError> {
    let mut first: Option<u64> = None;
    for certificate in chain {
        let at = not_after_unix(certificate.as_ref()).ok_or(RustlsError::Certificate)?;
        first = Some(first.map_or(at, |first| first.min(at)));
    }
    Ok(first)
}

/// `notAfter` of the X.509 certificate `der` encodes, in seconds since the Unix epoch (RFC 5280,
/// section 4.1: `Certificate`, its `tbsCertificate`, then `version` where present,
/// `serialNumber`, `signature`, `issuer` and `validity`, whose second time it is). A date before
/// the epoch is 0, long past either way. `None` for bytes that are no such certificate.
fn not_after_unix(der: &[u8]) -> Option<u64> {
    let (certificate, _) = take(SEQUENCE, der)?;
    let (tbs, _) = take(SEQUENCE, certificate)?;
    let (first, _, rest) = element(tbs)?;
    let rest = match first {
        VERSION => take(INTEGER, rest)?.1,
        INTEGER => rest,
        _ => return None,
    };
    let (_signature, rest) = take(SEQUENCE, rest)?;
    let (_issuer, rest) = take(SEQUENCE, rest)?;
    let (validity, _) = take(SEQUENCE, rest)?;
    let (_, _not_before, rest) = element(validity)?;
    let (kind, text, _) = element(rest)?;
    time_unix(kind, text)
}

/// The first element of `der`: its tag, its content and what follows it. `None` for a length
/// past the bytes, one stated in more than four bytes (no certificate is that long) or left
/// indefinite, and a tag whose number is written past its first byte, which no field read here
/// has.
fn element(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = der.split_first()?;
    if tag & 0x1f == 0x1f {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let (bytes, rest) = rest.split_at(count);
        let len = bytes.iter().try_fold(0usize, |len, &byte| {
            len.checked_mul(256)?.checked_add(usize::from(byte))
        })?;
        (len, rest)
    };
    if rest.len() < len {
        return None;
    }
    let (content, rest) = rest.split_at(len);
    Some((tag, content, rest))
}

/// The content of the first element of `der`, which must be a `tag`, and what follows it.
fn take(tag: u8, der: &[u8]) -> Option<(&[u8], &[u8])> {
    let (found, content, rest) = element(der)?;
    (found == tag).then_some((content, rest))
}

/// The two decimal digits of `text` at `at`.
fn two(text: &[u8], at: usize) -> Option<i64> {
    let digit = |byte: u8| byte.is_ascii_digit().then(|| i64::from(byte - b'0'));
    Some(digit(*text.get(at)?)? * 10 + digit(*text.get(at + 1)?)?)
}

/// A `Time` of a certificate in seconds since the Unix epoch, in the two forms RFC 5280 allows
/// (section 4.1.2.5): `UTCTime` as `YYMMDDHHMMSSZ`, whose year is 19YY from 50 and 20YY below
/// it, and `GeneralizedTime` as `YYYYMMDDHHMMSSZ`. `None` for any other form, and for a date no
/// calendar has.
fn time_unix(kind: u8, text: &[u8]) -> Option<u64> {
    let (year, rest) = match (kind, text.len()) {
        (UTC_TIME, 13) => {
            let year = two(text, 0)?;
            (
                if year >= 50 { 1900 + year } else { 2000 + year },
                &text[2..],
            )
        }
        (GENERALIZED_TIME, 15) => (two(text, 0)? * 100 + two(text, 2)?, &text[4..]),
        _ => return None,
    };
    if rest.get(10) != Some(&b'Z') {
        return None;
    }
    let (month, day) = (two(rest, 0)?, two(rest, 2)?);
    let (hour, minute, second) = (two(rest, 4)?, two(rest, 6)?, two(rest, 8)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=days).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let seconds = days_since_epoch(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(u64::try_from(seconds).unwrap_or(0))
}

/// The days from 1970-01-01 to the day `day` of `month` of `year` in the Gregorian calendar,
/// negative before it: the count over eras of 400 years, whose years begin in March so that a
/// leap day is an era's year's last.
fn days_since_epoch(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2001-01-01T00:00:00Z.
    const Y2001: u64 = 978_307_200;
    /// 4096-01-01T00:00:00Z.
    const Y4096: u64 = 67_090_118_400;

    /// One element of `tag` holding `content`, its length in the short form below 128 bytes and
    /// in the long form of one or two bytes from there.
    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let len = u16::try_from(content.len()).expect("a test element within 65535 bytes");
        match len.to_be_bytes() {
            [0, low] if low < 0x80 => out.push(low),
            [0, low] => out.extend([0x81, low]),
            [high, low] => out.extend([0x82, high, low]),
        }
        out.extend_from_slice(content);
        out
    }

    /// The encoding of a certificate whose validity ends at the element `not_after`, with the
    /// `version` field when `versioned`: a serial, an algorithm, an issuer whose length is in
    /// the long form, the validity and a subject, then the signature's two fields.
    fn certificate(versioned: bool, not_after: &[u8]) -> Vec<u8> {
        let mut tbs = Vec::new();
        if versioned {
            tbs.extend(tlv(VERSION, &tlv(INTEGER, &[2])));
        }
        tbs.extend(tlv(INTEGER, &[0x01, 0x02]));
        tbs.extend(tlv(SEQUENCE, &tlv(0x06, &[0x2a, 0x86, 0x48])));
        tbs.extend(tlv(SEQUENCE, &[0x31; 300]));
        let mut validity = tlv(UTC_TIME, b"000101000000Z");
        validity.extend_from_slice(not_after);
        tbs.extend(tlv(SEQUENCE, &validity));
        tbs.extend(tlv(SEQUENCE, &[]));
        let mut whole = tlv(SEQUENCE, &tbs);
        whole.extend(tlv(SEQUENCE, &[]));
        whole.extend(tlv(0x03, &[0x00]));
        tlv(SEQUENCE, &whole)
    }

    /// A certificate's time is read in the two forms a certificate may carry, a two-digit year
    /// from 50 in the last century and below it in this one, a date before the epoch as the
    /// epoch, and a leap day only in a leap year; any other form, and a date no calendar has, is
    /// no time. CONTROL: the epoch itself. Turned red by a year window read the other way, a
    /// leap rule that forgets the centuries, a field read past its range, and a form accepted
    /// without its `Z` or at another length.
    #[test]
    fn a_certificates_time_is_read_in_both_forms_and_refused_in_any_other() {
        assert_eq!(
            time_unix(UTC_TIME, b"700101000000Z"),
            Some(0),
            "CONTROL: the epoch"
        );
        assert_eq!(time_unix(UTC_TIME, b"010101000000Z"), Some(Y2001));
        assert_eq!(time_unix(UTC_TIME, b"490101000000Z"), Some(2_493_072_000));
        assert_eq!(
            time_unix(UTC_TIME, b"500101000000Z"),
            Some(0),
            "1950, before the epoch"
        );
        assert_eq!(time_unix(GENERALIZED_TIME, b"40960101000000Z"), Some(Y4096));
        assert_eq!(
            time_unix(GENERALIZED_TIME, b"20240229123456Z"),
            Some(1_709_210_096)
        );
        assert_eq!(
            time_unix(GENERALIZED_TIME, b"20000229000000Z"),
            Some(951_782_400),
            "a century that is a leap year"
        );
        assert_eq!(
            time_unix(GENERALIZED_TIME, b"99991231235959Z"),
            Some(253_402_300_799)
        );
        let refused: [(u8, &[u8]); 14] = [
            (GENERALIZED_TIME, b"20230229000000Z"),
            (GENERALIZED_TIME, b"19000229000000Z"),
            (GENERALIZED_TIME, b"20240431000000Z"),
            (GENERALIZED_TIME, b"20241301000000Z"),
            (GENERALIZED_TIME, b"20240001000000Z"),
            (GENERALIZED_TIME, b"20240100000000Z"),
            (GENERALIZED_TIME, b"20240101240000Z"),
            (GENERALIZED_TIME, b"20240101006000Z"),
            (GENERALIZED_TIME, b"20240101000060Z"),
            (GENERALIZED_TIME, b"2024010100000aZ"),
            (GENERALIZED_TIME, b"20240101000000.5Z"),
            (GENERALIZED_TIME, b"010101000000Z"),
            (UTC_TIME, b"0101010000000"),
            (UTC_TIME, b"0101010000Z"),
        ];
        for (kind, text) in refused {
            assert_eq!(time_unix(kind, text), None, "{kind:#x} {text:?}");
        }
        assert_eq!(
            time_unix(0x16, b"010101000000Z"),
            None,
            "a string that is no time"
        );
    }

    /// An element is read at the length it states, in the short form and the long, and what
    /// follows it is handed back; a length past the bytes, one left indefinite or stated in more
    /// than four bytes, and a tag written past its first byte are no element. CONTROL: an element
    /// of two bytes with one after it. Turned red by a length trusted past the bytes, which a
    /// slice at it panics on.
    #[test]
    fn an_element_is_read_at_its_stated_length_and_refused_past_the_bytes() {
        assert_eq!(
            element(&[0x04, 0x02, 1, 2, 9]),
            Some((0x04, &[1u8, 2][..], &[9u8][..])),
            "CONTROL: the short form"
        );
        const NOTHING: &[u8] = &[];
        let long = tlv(0x04, &[7; 200]);
        assert_eq!(element(&long), Some((0x04, &[7u8; 200][..], NOTHING)));
        let longer = tlv(0x04, &[7; 300]);
        assert_eq!(element(&longer), Some((0x04, &[7u8; 300][..], NOTHING)));
        assert_eq!(
            element(&[0x04, 0x84, 0, 0, 0, 1, 5]),
            Some((0x04, &[5u8][..], NOTHING))
        );
        let refused: [&[u8]; 9] = [
            &[],
            &[0x04],
            &[0x04, 0x03, 1, 2],
            &[0x04, 0x82, 0x01],
            &[0x04, 0x80, 1, 2],
            &[0x04, 0x85, 0, 0, 0, 0, 1, 5],
            &[0x04, 0x84, 0xff, 0xff, 0xff, 0xff],
            &[0x1f, 0x01, 0x00],
            &long[..long.len() - 1],
        ];
        for bytes in refused {
            assert_eq!(element(bytes), None, "{bytes:?}");
        }
    }

    /// The expiry of a certificate is the second time of its validity, whether or not the
    /// certificate states its version, in either form of the time; an encoding cut short
    /// anywhere, one whose first field is neither a version nor a serial, and a validity of one
    /// time are no certificate. CONTROL: a version 3 certificate ending in 2001. Turned red by a
    /// walk that reads `notBefore`, one that expects the version, and one that reads past an
    /// encoding cut short.
    #[test]
    fn the_expiry_of_a_certificate_is_its_validitys_second_time() {
        let ends_2001 = tlv(UTC_TIME, b"010101000000Z");
        let whole = certificate(true, &ends_2001);
        assert_eq!(not_after_unix(&whole), Some(Y2001), "CONTROL: version 3");
        assert_eq!(
            not_after_unix(&certificate(false, &ends_2001)),
            Some(Y2001),
            "a certificate that states no version"
        );
        let ends_4096 = tlv(GENERALIZED_TIME, b"40960101000000Z");
        assert_eq!(not_after_unix(&certificate(true, &ends_4096)), Some(Y4096));
        for len in 0..whole.len() {
            assert_eq!(not_after_unix(&whole[..len]), None, "cut at {len}");
        }
        assert_eq!(not_after_unix(&certificate(true, &[])), None, "one time");
        assert_eq!(
            not_after_unix(&certificate(true, &tlv(UTC_TIME, b"010230000000Z"))),
            None,
            "a date no calendar has"
        );
        let unversioned_by_a_string = tlv(SEQUENCE, &tlv(SEQUENCE, &tlv(0x04, &[1])));
        assert_eq!(not_after_unix(&unversioned_by_a_string), None);
        assert_eq!(not_after_unix(&tlv(0x04, &whole)), None, "no sequence");
    }

    /// A chain expires when the first of its certificates does, wherever in the chain that one
    /// is; a chain of none has no expiry, and a certificate whose expiry cannot be read refuses
    /// the chain. CONTROL: a chain of one. Turned red by the end certificate's date taken for the
    /// chain's, the latest taken for the least, and an unreadable certificate passed over.
    #[test]
    fn a_chain_expires_when_the_first_of_its_certificates_does() {
        let of = |not_after: &[u8]| CertificateDer::from(certificate(true, not_after));
        let near = of(&tlv(UTC_TIME, b"010101000000Z"));
        let far = of(&tlv(GENERALIZED_TIME, b"40960101000000Z"));
        assert_eq!(
            chain_expiry(core::slice::from_ref(&far)),
            Ok(Some(Y4096)),
            "CONTROL: a chain of one"
        );
        assert_eq!(chain_expiry(&[far.clone(), near.clone()]), Ok(Some(Y2001)));
        assert_eq!(chain_expiry(&[near.clone(), far]), Ok(Some(Y2001)));
        assert_eq!(chain_expiry(&[]), Ok(None));
        let unread = CertificateDer::from(vec![SEQUENCE, 0x00]);
        assert_eq!(chain_expiry(&[near, unread]), Err(RustlsError::Certificate));
    }
}
