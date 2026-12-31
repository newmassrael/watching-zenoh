// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The graph of the differential tests: see `Cargo.toml`. What is compared is in `tests/`; here is
//! what more than one of them judges a difference by.

/// Text no key expression the tests make spells, so a chunk of it is named by a wildcard alone.
const FRESH: &str = "z";

/// Whether `superset` includes `subset` by zenoh's definition, which is that it names every key
/// `subset` names, where zenoh 1.10.2 answers that it does not: a run of `*` before a `**` over a key
/// expression whose `**` stands elsewhere. `*/**` and `**/a` are such a pair: the one names every key
/// without a verbatim chunk, and upstream's walk relates a `**` of `subset` to a `**` alone.
///
/// The keys asked stand for every key `subset` names: a `*` or a `$*` spelled as [`FRESH`], and each
/// `**` as every number of such chunks up to one more than `superset` has. Whether `superset` names one
/// is upstream's own answer, so nothing here is judged by the crate under test.
pub fn upstream_misses_inclusion(superset: &str, subset: &str) -> bool {
    fn key(text: &str) -> &up_keyexpr::keyexpr {
        <&up_keyexpr::keyexpr>::try_from(text).expect("a key expression")
    }
    let (left, right) = (key(superset), key(subset));
    let chunks: Vec<&str> = superset.split('/').collect();
    let of_the_class =
        chunks.windows(2).any(|two| two == ["*", "**"]) && subset.split('/').any(|c| c == "**");
    if !of_the_class || left.includes(right) {
        return false;
    }
    assert!(
        !superset.contains(FRESH),
        "`{superset}` spells the text that stands for any other"
    );
    let most = chunks.len() + 1;
    let mut named: Vec<Vec<String>> = vec![Vec::new()];
    for chunk in subset.split('/') {
        let spelled: Vec<Vec<String>> = match chunk {
            "**" => (0..=most).map(|count| vec![FRESH.into(); count]).collect(),
            "*" => vec![vec![FRESH.into()]],
            _ => vec![vec![chunk.replace("$*", FRESH)]],
        };
        named = named
            .iter()
            .flat_map(|key| spelled.iter().map(|more| [&key[..], &more[..]].concat()))
            .collect();
    }
    // No chunk at all is no key, and nothing of the class above names it.
    named
        .iter()
        .all(|chunks| !chunks.is_empty() && left.intersects(key(&chunks.join("/"))))
}
