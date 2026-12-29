// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y92 (review S1) — the `@adv` key-expr namespace SSOT shared by the advanced
//! publisher (which CONSTRUCTS the `@adv/pub/<zid>/<disc>/_` KE for its cache /
//! token / heartbeat beacon) and the advanced subscriber (which MATCHES it with the
//! recovery / history / heartbeat-subscriber GETs + the beacon parser). Previously
//! the prefix lived as `advanced_publisher` consts while the subscriber hand-wrote
//! `@adv` / `pub` inline (x4), so the namespace had no single source of truth — a
//! drift on either side would silently break the recovery round-trip. zenoh's
//! analogue is the `KE_ADV_PREFIX` / `KE_EMPTY` consts + the `ke_liveliness`
//! builders (zenoh-ext admin.rs:48/58, advanced_publisher.rs:317-329).
//!
//! The functions are not gated by the advanced atoms' features: a runtime that hosts one half
//! (the publisher without the subscriber, say) links only the ones it calls, and the grammar
//! stays one text for every host.

use wz_session_core::text_out::{FixedText, TextOut};

use crate::advanced_contract::AdvancedContract;

use crate::prelude::*;

/// The `@adv` namespace prefix (zenoh `KE_ADV_PREFIX`, admin.rs:48).
pub const KE_ADV_PREFIX: &str = "@adv";

/// The publisher kind chunk under `@adv` (zenoh `pub`): `@adv/pub/...`.
pub const KE_ADV_PUB: &str = "pub";

/// R2552 — the `<eid|uhlc>` discriminator's TIMESTAMPED spelling, i.e. the
/// chunk that says a publisher orders by the timestamp's own id rather than by
/// a sequence number. Upstream's is a key expression constant,
/// `zenoh-ext/src/advanced_cache.rs` @ `pub(crate) static KE_UHLC: &keyexpr = ke!("uhlc");`,
/// compared at `zenoh-ext/src/advanced_subscriber.rs` @ `if parsed.eid() == KE_UHLC {`.
///
/// IT BELONGS HERE BECAUSE BOTH SIDES OF ONE WIRE TOKEN MUST SPELL IT ONCE.
/// The publisher wrote the literal inline while the subscriber had no reading
/// for it at all, which is how a shared vocabulary drifts: this module is the
/// `@adv` SSOT precisely so the emit and the parse cannot disagree, and the
/// chunk that decides WHICH SHAPE a token names is the last one that should
/// have been left to two independent string literals.
pub const KE_ADV_UHLC: &str = "uhlc";

/// The subscriber kind chunk under `@adv` (zenoh `KE_SUB`, admin.rs:56):
/// `@adv/sub/...`. The sibling of [`KE_ADV_PUB`] — a subscriber that opts into
/// detection publishes a liveliness token here so a third party can see it,
/// exactly as a publisher does under `pub`.
///
/// R2819 — upstream keeps `.subscriber_detection()` independent of `.recovery()`, so the
/// reading of this chunk does not depend on the recovery plane.
pub const KE_ADV_SUB: &str = "sub";

/// The trailing empty meta chunk zenoh appends to the `@adv` suffix
/// (`KE_EMPTY = ke!("_")`, zenoh admin.rs:58) "because of a routing matching bug"
/// (advanced_publisher.rs:328-329): the wildcard-tailed detection / recovery queries
/// (`.../@adv/*/<zid>/<eid>/**`) stay matchable through a zenoh router thanks to the
/// concrete `_` chunk. wz mirrors it so the `@adv` namespace is byte-identical.
pub const KE_EMPTY: &str = "_";

/// The publisher's own `@adv` KE: `<base>/@adv/pub/<zid_hex>/<discriminator>/_`
/// (the cache queryable + liveliness token + heartbeat-beacon KE). `discriminator`
/// is the `<eid>` (SequenceNumber sequencing) or `uhlc` (timestamp / none) chunk.
/// The subscriber's [`recovery_get_ke`] + [`publisher_detection_ke`] are the matching
/// wildcards (zenoh advanced_publisher.rs:317-329).
/// R2619 — `meta` is the caller's publisher-detection metadata, upstream's
/// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn publisher_detection_metadata<TryIntoKeyExpr>(mut self, meta: TryIntoKeyExpr) -> Self`.
/// `None` keeps the [`KE_EMPTY`] routing-workaround chunk, which is what this
/// function always emitted before. It SUBSTITUTES for that chunk rather than
/// being appended after it, and may itself be multi-chunk — exactly the shape
/// [`subscriber_adv_ke`] has carried since it was written, which is why the
/// publisher hardcoding `_` was the odd one out rather than the safe one.
///
/// A caller contributes a chunk, so the result is a key expression only where
/// that chunk and the base are: the publisher's plan judges it as it is made
/// and refuses it as `AdvancedPublisherError::InvalidAdvKeyexpr`.
pub fn publisher_adv_ke(
    base: &str,
    zid_hex: &str,
    discriminator: &str,
    meta: Option<&str>,
) -> String {
    let tail = meta.unwrap_or(KE_EMPTY);
    adv_ke(base, &[KE_ADV_PUB, zid_hex, discriminator, tail])
}

/// The key an advanced publisher or subscriber of the session whose zid's bytes are `zid` names
/// itself with, [`publisher_adv_ke`]'s or [`subscriber_adv_ke`]'s text: `kind` is [`KE_ADV_PUB`] or
/// [`KE_ADV_SUB`], and `eid` the `<eid>` chunk, `None` for [`KE_ADV_UHLC`] in its place. The zid and
/// the id are written into the key itself, with no text made for either, as zenoh-pico appends
/// each chunk to the key it builds (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `snprintf(buffer, sizeof(buffer), "%u", eid);`); one body for both declarations. The zid is in
/// zenoh's text: this is the key of the hosts that hand zenoh's contract.
pub fn entity_adv_ke(
    base: &str,
    kind: &str,
    zid: &[u8],
    eid: Option<u32>,
    meta: Option<&str>,
) -> String {
    let mut ke = String::new();
    write_entity_adv_ke(&mut ke, AdvancedContract::Zenoh, base, kind, zid, eid, meta);
    ke
}

/// [`entity_adv_ke`] written into `out`, with no memory of its own, the zid in `contract`'s text:
/// the key a door that keeps its keys in fixed memory declares an advanced entity on.
pub fn write_entity_adv_ke(
    out: &mut dyn TextOut,
    contract: AdvancedContract,
    base: &str,
    kind: &str,
    zid: &[u8],
    eid: Option<u32>,
    meta: Option<&str>,
) {
    let source = Source {
        contract,
        zid,
        eid: eid.into(),
    };
    write_chunks(
        out,
        base,
        kind,
        Some(&source),
        Some(meta.unwrap_or(KE_EMPTY)),
    );
}

/// The source a key names by its zid, in its contract's text, and its `<eid>` chunk.
struct Source<'a> {
    contract: AdvancedContract,
    zid: &'a [u8],
    eid: Eid,
}

/// The chunk after a source's zid.
#[derive(Clone, Copy)]
enum Eid {
    /// An entity's id.
    Of(u32),
    /// [`KE_ADV_UHLC`].
    Timestamped,
    /// None: the key names every source of the node.
    Every,
}

impl From<Option<u32>> for Eid {
    fn from(eid: Option<u32>) -> Self {
        eid.map_or(Self::Timestamped, Self::Of)
    }
}

/// `<base>/@adv/<kind>`, the source's two chunks when the key names one, and `tail`, the last
/// chunks, when it has any past those: every `@adv` key a host writes in place.
// Out of line: a chunk is a call on the sink, so each key written where it is asked would lay the
// calls of its chunks out again. The source is lent, so a caller writes it once and not again as
// this call's argument.
#[inline(never)]
fn write_chunks(
    out: &mut dyn TextOut,
    base: &str,
    kind: &str,
    source: Option<&Source<'_>>,
    tail: Option<&str>,
) {
    out.push_str(base);
    for chunk in ["/", KE_ADV_PREFIX, "/", kind] {
        out.push_str(chunk);
    }
    if let Some(Source { contract, zid, eid }) = source {
        out.push_str("/");
        contract.write_zid(zid, out);
        if !matches!(eid, Eid::Every) {
            out.push_str("/");
        }
        match *eid {
            Eid::Of(eid) => out.push_u64(u64::from(eid)),
            Eid::Timestamped => out.push_str(KE_ADV_UHLC),
            Eid::Every => {}
        }
    }
    if let Some(tail) = tail {
        out.push_str("/");
        out.push_str(tail);
    }
}

/// `<base>/@adv` and each of `chunks` after a `/`: every `@adv` key expression above, written
/// without `core::fmt`.
fn adv_ke(base: &str, chunks: &[&str]) -> String {
    let mut ke = String::from(base);
    ke.push('/');
    ke.push_str(KE_ADV_PREFIX);
    for chunk in chunks {
        ke.push('/');
        ke.push_str(chunk);
    }
    ke
}

/// `eid` in decimal, as `{eid}` prints it.
fn eid_text(eid: u32) -> wz_session_core::text_out::FixedText<10> {
    let mut text = wz_session_core::text_out::FixedText::new();
    text.push_u64(u64::from(eid));
    text
}

/// The subscriber's own detection KE:
/// `<base>/@adv/sub/<zid_hex>/<eid>/[<meta>|_]` — the liveliness token a
/// subscriber declares when it opts into being detectable.
///
/// BOTH references build this suffix and they agree chunk for chunk: zenoh-ext
/// `KE_ADV_PREFIX / KE_SUB / zid / eid / [meta | KE_EMPTY]`
/// (advanced_subscriber.rs:1151-1160) and zenoh-pico's
/// `// suffix = KE_ADV_PREFIX / KE_SUB / ZID / EID / [ metadata | KE_EMPTY ]`
/// (advanced_subscriber.c:1651-1655). The trailing `_` when no metadata is
/// given is not cosmetic — it is the same routing-matching workaround
/// [`KE_EMPTY`] documents for the publisher, and zenoh's own comment says so.
///
/// `meta` is a caller-supplied key expression appended to convey application
/// metadata; it may itself be multi-chunk, which is why it substitutes for the
/// single `_` chunk rather than being appended after it.
pub fn subscriber_adv_ke(base: &str, zid_hex: &str, eid: u32, meta: Option<&str>) -> String {
    let tail = meta.unwrap_or(KE_EMPTY);
    adv_ke(base, &[KE_ADV_SUB, zid_hex, eid_text(eid).prefix(), tail])
}

/// The sample-driven / bounded recovery GET KE: `<base>/@adv/*/<zid_hex>/<eid>/**`.
/// The `*` matches the publisher's `pub` kind chunk and the `**` its trailing `_`
/// meta chunk, so it resolves a specific `(zid, eid)` source's cache (zenoh
/// advanced_subscriber.rs:710-715).
pub fn recovery_get_ke(base: &str, zid_hex: &str, eid: u32) -> String {
    adv_ke(base, &["*", zid_hex, eid_text(eid).prefix(), "**"])
}

/// [`recovery_get_ke`] written into `out`, the source named by its zid's bytes in `contract`'s
/// text, with no memory of its own: the key a host that asks its gets from fixed memory sends. No
/// `eid` names the node's timestamped source.
pub fn write_recovery_get_ke(
    out: &mut dyn TextOut,
    contract: AdvancedContract,
    base: &str,
    zid: &[u8],
    eid: Option<u32>,
) {
    let source = Source {
        contract,
        zid,
        eid: eid.into(),
    };
    write_chunks(out, base, "*", Some(&source), Some("**"));
}

/// The key of a get of every cache of one node, `<base>/@adv/*/<zid>/**`, the node named by its
/// zid's bytes in `contract`'s text, written into `out` with no memory of its own.
pub fn write_node_get_ke(
    out: &mut dyn TextOut,
    contract: AdvancedContract,
    base: &str,
    zid: &[u8],
) {
    let source = Source {
        contract,
        zid,
        eid: Eid::Every,
    };
    write_chunks(out, base, "*", Some(&source), Some("**"));
}

/// The startup history GET KE: `<base>/@adv/**` (every cached sample under the
/// `@adv` namespace, across all publishers).
pub fn history_get_ke(base: &str) -> String {
    adv_ke(base, &["**"])
}

/// [`history_get_ke`] written into `out`, with no memory of its own.
pub fn write_history_get_ke(out: &mut dyn TextOut, base: &str) {
    write_chunks(out, base, "**", None, None);
}

/// The publisher-detection subscriber KE: `<base>/@adv/pub/**` (the `@adv/pub`
/// namespace covering every publisher). The single SSOT for this KE across its
/// consumers (R311y102 review): the heartbeat-beacon DATA subscriber (which
/// decodes each publisher's last-sn beacon), the late-publisher LIVELINESS
/// subscriber (which fires on each publisher's `@adv` token Put/Delete), the
/// `ze_advanced_subscriber_detect_publishers` doors of both C ABIs, and —
/// R2816 — `AdvancedSubscriber::detect_publishers`, upstream's
/// `zenoh-ext/src/advanced_subscriber.rs` @ `.declare_subscriber(self.subscriber.key_expr() / KE_ADV_PREFIX / KE_PUB / KE_STARSTAR)`.
///
/// R2816 — renamed from `heartbeat_sub_ke`: the old name was one consumer's, and the third
/// consumer exists in every advanced-subscriber build, as upstream's does.
pub fn publisher_detection_ke(base: &str) -> String {
    adv_ke(base, &[KE_ADV_PUB, "**"])
}

/// [`publisher_detection_ke`] written into `out`, with no memory of its own.
pub fn write_publisher_detection_ke(out: &mut dyn TextOut, base: &str) {
    write_chunks(out, base, KE_ADV_PUB, None, Some("**"));
}

/// An `@adv` key written in place, with no memory of its own: as long as the longest key a
/// session stores.
pub type AdvKey = FixedText<{ wz_session_core::caps::MAX_KEYEXPR_BYTES }>;

/// The key every publisher of `base` is detected on, `<base>/@adv/pub/**`
/// ([`write_publisher_detection_ke`]), written in `key`, where its caller keeps it, and read from
/// it: the one writer of it for the subscriber's heartbeat and late-publisher subscriptions and for
/// the C ABIs' detection doors. `None` for a key longer than a session stores, which no session
/// would declare. The key is written in place and not returned, so no copy of a key's room is
/// made on the way (R4800).
// Out of line: the subscriber's declaration and the C ABIs' detection doors each ask for it.
#[inline(never)]
pub fn publisher_detection_key<'k>(base: &str, key: &'k mut AdvKey) -> Option<&'k str> {
    key.clear();
    write_publisher_detection_ke(key, base);
    key.finish().ok()
}

#[cfg(test)]
mod tests {
    use wz_session_core::text_out::FixedText;
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    use wz_session_core::zid_hex::zid_to_zenoh_hex;

    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    use super::{entity_adv_ke, write_node_get_ke, KE_ADV_SUB, KE_ADV_UHLC};
    use super::{
        history_get_ke, publisher_adv_ke, publisher_detection_ke, recovery_get_ke,
        subscriber_adv_ke, write_entity_adv_ke, write_history_get_ke, write_publisher_detection_ke,
        write_recovery_get_ke, KE_ADV_PUB,
    };
    use crate::advanced_contract::AdvancedContract;

    /// An entity's key written from its zid's bytes and its id is the text the hex spellings
    /// make, for the publisher's two discriminators and the subscriber's, with and without
    /// metadata, for a zid whose hex drops a leading zero and one that keeps every digit. Turned
    /// red by a chunk written in another order, an id written other than in decimal, a zid
    /// written other than as zenoh's hex, or metadata of no bytes left out, whose empty last chunk
    /// is what refuses the key.
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    #[test]
    fn an_entitys_key_written_from_its_bytes_is_the_hex_spellings() {
        for zid in [&[0x02][..], &[0xAB, 0xCD, 0xEF, 0x01][..]] {
            let hex = zid_to_zenoh_hex(zid);
            for meta in [None, Some("m/n"), Some("")] {
                assert_eq!(
                    entity_adv_ke("demo/data", KE_ADV_PUB, zid, Some(4_294_967_295), meta),
                    publisher_adv_ke("demo/data", &hex, "4294967295", meta)
                );
                assert_eq!(
                    entity_adv_ke("demo/data", KE_ADV_PUB, zid, None, meta),
                    publisher_adv_ke("demo/data", &hex, KE_ADV_UHLC, meta)
                );
                assert_eq!(
                    entity_adv_ke("demo/data", KE_ADV_SUB, zid, Some(0), meta),
                    subscriber_adv_ke("demo/data", &hex, 0, meta)
                );
            }
        }
        assert_eq!(
            entity_adv_ke("demo/data", KE_ADV_PUB, &[0x02], Some(7), None),
            "demo/data/@adv/pub/2/7/_"
        );
    }

    /// Each `@adv` key expression is its chunks under `<base>/@adv`, one `/` between each.
    /// Turned red by a chunk left out, doubled or out of order, or an id written other than in
    /// decimal.
    #[test]
    fn each_adv_key_is_its_chunks_in_order() {
        assert_eq!(
            publisher_adv_ke("demo/data", "a0b1", "7", None),
            "demo/data/@adv/pub/a0b1/7/_"
        );
        assert_eq!(
            publisher_adv_ke("demo/data", "a0b1", "uhlc", Some("m/n")),
            "demo/data/@adv/pub/a0b1/uhlc/m/n"
        );
        assert_eq!(
            subscriber_adv_ke("demo/data", "a0b1", 4_294_967_295, None),
            "demo/data/@adv/sub/a0b1/4294967295/_"
        );
        assert_eq!(
            recovery_get_ke("demo/data", "a0b1", 0),
            "demo/data/@adv/*/a0b1/0/**"
        );
        assert_eq!(history_get_ke("demo/data"), "demo/data/@adv/**");
        assert_eq!(publisher_detection_ke("demo/data"), "demo/data/@adv/pub/**");
    }

    /// The written keys are the owned spellings' texts, for a zid whose hex drops a leading zero
    /// and for one that keeps every digit; a buffer too short for the key reports it and hands no
    /// text cut short.
    #[test]
    fn the_written_get_keys_are_the_owned_ones() {
        let mut written: FixedText<128> = FixedText::new();
        write_history_get_ke(&mut written, "demo/**");
        assert_eq!(written.finish(), Ok(history_get_ke("demo/**").as_str()));
        let mut written: FixedText<128> = FixedText::new();
        write_publisher_detection_ke(&mut written, "demo/**");
        assert_eq!(
            written.finish(),
            Ok(publisher_detection_ke("demo/**").as_str())
        );

        let mut key = super::AdvKey::new();
        assert_eq!(
            super::publisher_detection_key("demo/**", &mut key)
                .map(|key| key == publisher_detection_ke("demo/**")),
            Some(true),
            "the detection key is the grammar's, written in place"
        );
        let long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES);
        assert!(
            super::publisher_detection_key(&long, &mut key).is_none(),
            "a detection key longer than a session stores is none"
        );

        let mut short: FixedText<12> = FixedText::new();
        write_history_get_ke(&mut short, "demo/data");
        assert!(short.finish().is_err(), "a key past the buffer is refused");
    }

    /// A recovery get's key under zenoh's contract is the owned one, its zid in zenoh's text,
    /// for a zid whose hex drops a leading zero and for one that keeps every digit. Turned red
    /// by the written key differing from the owned one.
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    #[test]
    fn a_written_recovery_key_under_zenohs_contract_is_the_owned_one() {
        for zid in [&[0x02][..], &[0xAB, 0xCD, 0xEF, 0x01][..]] {
            let mut written: FixedText<128> = FixedText::new();
            write_recovery_get_ke(
                &mut written,
                AdvancedContract::Zenoh,
                "demo/data",
                zid,
                Some(7),
            );
            assert_eq!(
                written.finish(),
                Ok(recovery_get_ke("demo/data", &zid_to_zenoh_hex(zid), 7).as_str())
            );
        }
    }

    /// The key of every cache of a node ends in its zid, and the one of its timestamped source names
    /// that. Turned red by a node's key that names an entity, or by a source with none that names
    /// the first.
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    #[test]
    fn a_nodes_key_and_its_timestamped_sources_name_no_entity() {
        let contract = AdvancedContract::Zenoh;
        let mut written: FixedText<128> = FixedText::new();
        write_node_get_ke(&mut written, contract, "demo", &[0xAB]);
        assert_eq!(written.finish(), Ok("demo/@adv/*/ab/**"));
        let mut written: FixedText<128> = FixedText::new();
        write_recovery_get_ke(&mut written, contract, "demo", &[0xAB], None);
        assert_eq!(written.finish(), Ok("demo/@adv/*/ab/uhlc/**"));
    }

    /// Every key a door of `contract` writes for the zid `[0x02]` spells it `text`.
    fn keys_spell_the_zid(contract: AdvancedContract, text: &str) {
        let zid = [0x02];
        let mut written: FixedText<128> = FixedText::new();
        write_entity_adv_ke(
            &mut written,
            contract,
            "demo",
            KE_ADV_PUB,
            &zid,
            Some(7),
            None,
        );
        assert_eq!(
            written.finish(),
            Ok(publisher_adv_ke("demo", text, "7", None).as_str())
        );
        let mut written: FixedText<128> = FixedText::new();
        write_recovery_get_ke(&mut written, contract, "demo", &zid, Some(7));
        assert_eq!(
            written.finish(),
            Ok(recovery_get_ke("demo", text, 7).as_str())
        );
    }

    /// Under zenoh's contract every key a door writes spells the zid as zenoh does, its leading
    /// zeros left out. Turned red by a writer that takes zenoh-pico's text for zenoh's contract.
    #[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
    #[test]
    fn zenohs_keys_spell_the_zid_in_zenohs_text() {
        keys_spell_the_zid(AdvancedContract::Zenoh, "2");
    }

    /// Under zenoh-pico's contract every key a door writes spells the zid as zenoh-pico does, 32
    /// digits with the leading zeros. Turned red by a writer that takes zenoh's text whatever the
    /// contract.
    #[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
    #[test]
    fn zenoh_picos_keys_spell_the_zid_in_32_digits() {
        keys_spell_the_zid(
            AdvancedContract::ZenohPico,
            "00000000000000000000000000000002",
        );
    }

    /// Every channel an advanced subscriber derives of a base in canon form, a `**`-tailed base
    /// among them, is in canon form too, so it is declared and asked as it is made. Turned red by
    /// a derivation whose chunk after the base a `**` would absorb.
    #[test]
    fn every_key_derived_of_a_canon_base_is_in_canon_form() {
        use wz_session_core::keyexpr_canon::validate_keyexpr;
        for base in [
            "demo/example/**",
            "**",
            "a/**",
            "**/a",
            "demo/example/thing",
            "demo/*/thing",
            "**/a/b",
            "**/c/*",
        ] {
            assert_eq!(validate_keyexpr(base), Ok(()), "{base}");
            for derived in [
                publisher_detection_ke(base),
                history_get_ke(base),
                recovery_get_ke(base, "a0b1c2d3e4f5", 1),
            ] {
                assert_eq!(validate_keyexpr(&derived), Ok(()), "{derived}");
            }
        }
        assert_eq!(
            publisher_detection_ke("demo/example/**"),
            "demo/example/**/@adv/pub/**"
        );
    }
}
