// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

#[test]
fn rust_items_strip_a_test_module_and_a_test_only_all() {
    let text = "pub fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { let _ = '}'; }\n}\n#[cfg(all(test, feature = \"x\"))]\nfn g() {}\npub fn h() {}\n";
    assert_eq!(
        without_test_items(text).as_deref(),
        Some("pub fn f() {}\n\n\npub fn h() {}\n")
    );
}

#[test]
fn rust_items_keep_what_a_build_without_test_compiles() {
    for text in [
        "#[cfg(any(test, feature = \"x\"))]\nfn a() {}\n",
        "#[cfg(not(test))]\nfn a() {}\n",
        "#[cfg(all(not(test), unix))]\nfn a() {}\n",
        "#[cfg(all(any(test, unix), feature = \"x\"))]\nfn a() {}\n",
        "#[cfg(test_utils)]\nfn a() {}\n",
        "#[cfg(feature = \"test\")]\nfn a() {}\n",
        "// #[cfg(test)] mod x;\nfn a() {}\n",
        "/* outer /* #[cfg(test)] */ mod y; */\nfn a() {}\n",
        "const S: &str = \"#[cfg(test)] mod x;\";\n",
        "const R: &str = r#\"a \" #[cfg(test)] mod x;\"#;\n",
        // Red if an attribute inside a macro's tokens is stripped: it expands in its caller.
        "macro_rules! m { () => { #[cfg(test)] mod t {} } }\n",
        "m! { #[cfg(test)] fn a() {} }\n",
    ] {
        assert_eq!(without_test_items(text), None, "{text:?}");
    }
}

#[test]
fn rust_items_end_an_item_where_it_ends() {
    let cases = [
        (
            "struct S { #[cfg(test)] a: [u8; 2], b: u8 }\n",
            "struct S { , b: u8 }\n",
        ),
        (
            "struct S { a: u8, #[cfg(test)] b: u8 }\n",
            "struct S { a: u8, }\n",
        ),
        (
            "#[cfg(test)]\nuse a::b;\nfn c<'a>(x: &'a u8) {}\n",
            "\nfn c<'a>(x: &'a u8) {}\n",
        ),
        (
            "#[cfg(test)]\n#[path = \"t.rs\"]\npub(crate) mod t;\nmod k;\n",
            "\nmod k;\n",
        ),
        (
            "fn f() { #[cfg(test)] { a(); } b(); }\n",
            "fn f() {  b(); }\n",
        ),
    ];
    for (text, kept) in cases {
        assert_eq!(without_test_items(text).as_deref(), Some(kept), "{text:?}");
    }
}

#[test]
fn rust_items_list_modules_and_strings_on_each_side() {
    let text = "#[cfg(test)]\n#[path = \"t.rs\"]\npub(crate) mod t;\n#[cfg(test)]\nmod unit;\nmod k;\n#[cfg(test)]\nmod inline { const A: &str = \"tests/a\"; }\nconst B: &str = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/tests/b\");\n";
    let scan = rust_scan(text);
    assert_eq!(
        scan.test_mods,
        vec![
            ("t".to_string(), Some("t.rs".to_string())),
            ("unit".to_string(), None)
        ]
    );
    assert_eq!(scan.mods, vec!["k".to_string()]);
    assert_eq!(
        scan.kept_strings,
        vec!["CARGO_MANIFEST_DIR".to_string(), "/tests/b".to_string()]
    );
    assert_eq!(scan.strings.len(), 4, "{:?}", scan.strings);
    let kept = without_test_items(text).expect("a stripped text");
    assert_eq!(
        scan.free,
        Some(crate::digest::hex(&Sha256::digest(kept.as_bytes())))
    );
    assert_eq!(rust_scan("fn a() {}\n").free, None);
}

#[test]
fn rust_items_list_each_declared_run_time_read_with_the_test_only_ones_apart() {
    let scan = rust_scan(concat!(
        "fn f(s: S) { data(\"docs/a.md\"); s.data(\"no\"); data(x); wz_codegen_build::data_dir(\"d\"); }\n",
        "#[cfg(test)]\nmod t { fn g() { data(\"docs/t.md\"); } }\n"
    ));
    // Red if a declaration is missed, a method's literal or a value is read as one, or a test-only
    // declaration counts as kept.
    assert_eq!(scan.data, vec!["docs/a.md", "d", "docs/t.md"]);
    assert_eq!(scan.kept_data, vec!["docs/a.md", "d"]);
}

#[test]
fn rust_items_read_literals_as_rustc_does() {
    let text = "const A: char = '\"';\nconst B: u8 = b'\\'';\nconst C: &[u8] = br##\"x\"#y\"##;\nconst D: char = '\\u{1F600}';\nfn e<'a>() -> &'a str { \"q\\\"r\" }\n";
    let scan = rust_scan(text);
    assert_eq!(
        scan.strings,
        vec!["x\"#y".to_string(), "q\\\"r".to_string()]
    );
}

/// Red if a module whose items may reach past it is read as private (a change of it would move
/// only its own tests), or one whose items cannot is not.
#[test]
fn rust_items_read_a_module_as_private_only_where_nothing_reaches_past_it() {
    let cases: [(&str, bool); 17] = [
        (
            "#[test]\nfn t() { assert_eq!(f(), vec![1]); }\nfn f() -> Vec<u8> { vec![1] }\n",
            true,
        ),
        (
            "#![allow(dead_code)]\nuse super::*;\nmod inner { #[test]\n#[should_panic(expected = \"x\")]\nfn t() {} }\n",
            true,
        ),
        (
            "macro_rules! m { () => {} }\n#[derive(Debug, Clone)]\nstruct S;\nconst P: &str = \"pub impl\";\n",
            true,
        ),
        (
            "// pub fn hidden() {}\n#[cfg(test)]\n#[path = \"x.rs\"]\nmod x;\n",
            true,
        ),
        ("pub fn helper() {}\n", false),
        ("pub(crate) fn helper() {}\n", false),
        ("struct S;\nimpl S { fn f(&self) {} }\n", false),
        (
            "struct S;\nimpl Clone for S { fn clone(&self) -> S { S } }\n",
            false,
        ),
        ("#[macro_export]\nmacro_rules! m { () => {} }\n", false),
        ("#[macro_use]\nmod m;\n", false),
        ("define_items!{ a }\nfn f() {}\n", false),
        ("mod inner { define_items!{ a } }\n", false),
        ("#[tokio::test]\nasync fn t() {}\n", false),
        ("#[no_mangle]\nfn f() {}\n", false),
        ("#[cfg_attr(test, derive(Debug))]\nstruct S;\n", false),
        ("#[derive(serde::Serialize)]\nstruct S;\n", false),
        ("extern crate alloc;\n", false),
    ];
    for (text, want) in cases {
        assert_eq!(rust_scan(text).private, want, "{text:?}");
    }
}

/// Red if a text that may load a module elsewhere than its name says is read as plain (the module
/// path of a file under it would be read from a place it does not load), or one that cannot is not.
#[test]
fn rust_items_read_a_text_as_plain_only_where_each_module_is_where_its_name_says() {
    let cases: [(&str, bool); 7] = [
        (
            "mod a;\npub mod b;\n#[cfg(test)]\nmod c;\nmod d { fn f() {} }\nfn g() { m!(); }\n",
            true,
        ),
        ("macro_rules! m { () => {} }\nmod a;\n", true),
        ("mod d { mod a; }\n", false),
        ("#[path = \"x.rs\"]\nmod a;\n", false),
        ("#[macro_use]\nmod a;\n", false),
        ("mods!{ a }\n", false),
        ("include!(\"more.rs\");\n", false),
    ];
    for (text, want) in cases {
        assert_eq!(rust_scan(text).plain_mods, want, "{text:?}");
    }
}

/// Red if a `cfg` is read as asking for a feature it does not need (a file a build compiles would
/// be left out of its key), or one it needs is not read.
#[test]
fn rust_items_read_the_features_the_cfg_of_a_module_asks_for() {
    type Asked<'a> = &'a [&'a [&'a str]];
    type Case<'a> = (&'a str, Asked<'a>, &'a [(&'a str, Asked<'a>)]);
    const NONE: Asked = &[&[]];
    let cases: [Case; 14] = [
        (
            "#[cfg(feature = \"x\")]\nmod a;\nmod b;\n",
            NONE,
            &[("a", &[&["x"]]), ("b", NONE)],
        ),
        (
            "#![cfg(feature = \"x\")]\n#![allow(dead_code)]\npub mod a;\n",
            &[&["x"]],
            &[("a", NONE)],
        ),
        (
            "#[cfg(any(feature = \"x\", all(feature = \"y\", feature = \"z\")))]\npub(crate) mod a;\n",
            NONE,
            &[("a", &[&["x"], &["y", "z"]])],
        ),
        (
            "#[cfg(feature = \"x\")]\n#[cfg(feature = \"y\")]\nmod a;\n",
            NONE,
            &[("a", &[&["x", "y"]])],
        ),
        (
            "#[cfg(all(test, feature = \"x\"))]\nmod a;\n",
            NONE,
            &[("a", &[&["x"]])],
        ),
        (
            "#[cfg(any(test, feature = \"x\"))]\nmod a;\n",
            NONE,
            &[("a", &[&[], &["x"]])],
        ),
        (
            "#[cfg(not(feature = \"x\"))]\nmod a;\n#[cfg(unix)]\nmod b;\n",
            NONE,
            &[("a", NONE), ("b", NONE)],
        ),
        (
            "#[cfg(target_os = \"linux\")]\nmod a;\n",
            NONE,
            &[("a", NONE)],
        ),
        (
            "#[cfg(feature = \"x\")]\n#[path = \"y.rs\"]\nmod a;\n",
            NONE,
            &[("a", NONE)],
        ),
        (
            "#[cfg(feature = \"x\")]\nfn f() {}\nmod a;\n",
            NONE,
            &[("a", NONE)],
        ),
        (
            "#[cfg(feature = \"x\")]\nmod m { mod a; }\n",
            NONE,
            &[("a", NONE)],
        ),
        (
            "mod m { #![cfg(feature = \"x\")]\n#[cfg(feature = \"x\")]\nmod a; }\n",
            NONE,
            &[("a", NONE)],
        ),
        (
            "// #[cfg(feature = \"x\")]\nmod a;\ncfg_if! { if #[cfg(feature = \"x\")] { mod b; } }\n",
            NONE,
            &[("a", NONE), ("b", NONE)],
        ),
        ("#![cfg(any())]\n", &[], &[]),
    ];
    let owned = |asked: Asked| -> Needs {
        asked
            .iter()
            .map(|alt| alt.iter().map(|f| f.to_string()).collect())
            .collect()
    };
    for (text, own, mods) in cases {
        let scan = rust_scan(text);
        let want: Vec<(String, Needs)> = mods
            .iter()
            .map(|(name, asked)| (name.to_string(), owned(asked)))
            .collect();
        assert_eq!(
            (scan.own_cfg, scan.mod_cfgs),
            (owned(own), want),
            "{text:?}"
        );
    }
}
