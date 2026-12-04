// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Comments and literal bodies blanked, by the language's own lexer.
//!
//! `scripts/lib/rust_comments.py` (`strip_comments`) does this with a hand-written scanner that
//! decides `'` by shape and knows the string forms it was taught. Here the decision is the
//! lexer rustc itself runs (`ra_ap_rustc_lexer`), so every literal and comment form the language
//! has is read as the compiler reads it.
//!
//! What differs from the Python scanner, each on purpose:
//!
//! * A comment is BLANKED, not removed: every byte but a line break becomes a space, so the text
//!   keeps its length and every offset into it is an offset into the file and into its syntax.
//!   Line numbers agree with the Python scanner's in every case. A comment between two tokens
//!   stays a separator (`a/**/b` is two tokens to rustc and here, one word to the Python
//!   scanner).
//! * A C string (`c"..."`, `cr#"..."#`) is a literal: the Python scanner reads `cr"..."` as an
//!   ordinary string after an identifier, so a `\\` or `\"` in its body moves where it thinks the
//!   literal ends.
//! * A shebang line is left as written and not lexed (`strip_shebang`); the Python scanner lexes it
//!   as code.
//! * A literal's body is blanked byte by byte rather than character by character, so a non-ASCII
//!   character becomes as many spaces as it has bytes. Only the count of spaces differs.
//!
//! On text rustc accepts, every other output is the Python scanner's byte for byte; the tests
//! below hold the cases its selftest holds.

use ra_ap_rustc_lexer::{strip_shebang, Cursor, FrontmatterAllowed, LiteralKind, TokenKind};
use std::ops::Range;

/// What becomes of a string or character literal's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Literals {
    /// Kept as written: a caller searching literals for a needle needs their text.
    Keep,
    /// Blanked, quotes, prefixes and line breaks kept: a caller counting brackets to find a
    /// scope must not see the brace inside `format!("{addr}")` or `'{'`.
    Blank,
}

/// `text` with every comment, and with [`Literals::Blank`] every literal's body, turned into
/// spaces, line breaks kept: the same length and the same lines as `text`.
pub fn strip(text: &str, literals: Literals) -> String {
    let mut out = text.as_bytes().to_vec();
    let mut pos = strip_shebang(text).unwrap_or(0);
    'text: while pos < text.len() {
        let mut cursor = Cursor::new(&text[pos..], FrontmatterAllowed::No);
        loop {
            let token = cursor.advance_token();
            let len = token.len as usize;
            match token.kind {
                TokenKind::Eof => break 'text,
                // `#"` and `##` are reserved only from edition 2024, where code holding them
                // does not compile; before it they are a `#` and what follows, as rustc splits
                // them for an older edition. The lexer took the second character into the
                // token, so lexing resumes right after the `#`.
                TokenKind::GuardedStrPrefix => {
                    pos += 1;
                    continue 'text;
                }
                TokenKind::LineComment { .. } | TokenKind::BlockComment { .. } => {
                    blank(&mut out[pos..pos + len]);
                }
                TokenKind::Literal { kind, suffix_start } if literals == Literals::Blank => {
                    let token_text = &text[pos..pos + len];
                    if let Some(body) = literal_body(token_text, kind, suffix_start as usize) {
                        blank(&mut out[pos + body.start..pos + body.end]);
                    }
                }
                _ => {}
            }
            pos += len;
        }
    }
    String::from_utf8(out).expect("blanking whole characters keeps the text UTF-8")
}

/// Every byte of `bytes` but a line break, as a space.
fn blank(bytes: &mut [u8]) {
    for b in bytes.iter_mut().filter(|b| **b != b'\n') {
        *b = b' ';
    }
}

/// The range of a literal token's body inside the token: after its opening quote (and any
/// prefix and hashes), up to its closing quote, or to the token's end when it is unterminated.
/// None for a number, which has no body.
fn literal_body(token: &str, kind: LiteralKind, suffix_start: usize) -> Option<Range<usize>> {
    let (quote, close) = match kind {
        LiteralKind::Str { terminated }
        | LiteralKind::ByteStr { terminated }
        | LiteralKind::CStr { terminated } => (
            '"',
            if terminated {
                suffix_start - 1
            } else {
                suffix_start
            },
        ),
        LiteralKind::Char { terminated } | LiteralKind::Byte { terminated } => (
            '\'',
            if terminated {
                suffix_start - 1
            } else {
                suffix_start
            },
        ),
        LiteralKind::RawStr { n_hashes }
        | LiteralKind::RawByteStr { n_hashes }
        | LiteralKind::RawCStr { n_hashes } => (
            '"',
            match n_hashes {
                Some(hashes) => suffix_start - 1 - usize::from(hashes),
                None => suffix_start,
            },
        ),
        LiteralKind::Int { .. } | LiteralKind::Float { .. } => return None,
    };
    let open = token.find(quote)? + 1;
    Some(open..close.max(open))
}

#[cfg(test)]
mod tests {
    use super::{strip, Literals};

    fn keep(text: &str) -> String {
        strip(text, Literals::Keep)
    }

    fn lines(text: &str) -> usize {
        text.matches('\n').count()
    }

    /// The stripping cases of `rust_comments.py`'s selftest: the needle is gone and the line
    /// count is the source's.
    #[test]
    fn a_comment_of_every_form_is_gone_and_its_lines_stay() {
        let cases = [
            ("let a = 1; // #[test]\n", "#[test]"),
            ("//! #[test] #[ignore]\nfn real() {}\n", "#[test]"),
            ("/// `wz_probe_name`\n", "wz_probe_name"),
            ("/* fn hidden() { \"key\" } */\nfn real() {}\n", "hidden"),
            ("/* outer /* inner */ still_inside */\n", "still_inside"),
        ];
        for (src, needle) in cases {
            let stripped = keep(src);
            assert!(!stripped.contains(needle), "{needle} survived in {src:?}");
            assert_eq!(lines(&stripped), lines(src), "{src:?} moved its lines");
            assert_eq!(stripped.len(), src.len(), "{src:?} changed its length");
        }
    }

    #[test]
    fn code_survives_and_a_whole_line_comment_does_not() {
        let stripped = keep("fn real() {}\n// gone\n");
        assert!(stripped.contains("fn real() {}"));
        assert!(!stripped.contains("gone"));
    }

    /// A `/*` that opens no comment blanks nothing after it: in a line comment, in a string, in
    /// a raw string.
    #[test]
    fn a_comment_shape_that_is_no_comment_blanks_nothing() {
        let cases = [
            "//! a `<ke>/@adv/pub/**` note\nfn real() {}\n//! and `**/@adv` closes it\n",
            "let k = (\"a/b\", \"a/*\");\nfn real() {}\nlet j = (\"**/x\", \"y\");\n",
            "let s = r#\"/* opened\"#;\nfn real() {}\nlet t = r#\"*/ closed\"#;\n",
        ];
        for src in cases {
            assert!(keep(src).contains("fn real() {}"), "{src:?}");
        }
    }

    #[test]
    fn a_raw_string_is_data_and_ends_at_its_terminator() {
        assert!(keep("let s = r#\"// not a comment\"#;\n").contains("not a comment"));
        assert!(keep("let s = r#\"\"#;\nfn real() {}\n").contains("fn real"));
    }

    #[test]
    fn a_quote_character_and_a_lifetime_are_told_apart() {
        let quoted = keep("let q = '\"';\n// hidden by a quote\nlet r = \"x\";\n");
        assert!(!quoted.contains("hidden by a quote"));
        let lifetime =
            keep("fn f<'a>(y: &'a str) -> &'a str {\n    // hidden by a lifetime\n    y\n}\n");
        assert!(!lifetime.contains("hidden by a lifetime"));
    }

    /// `Literals::Blank`: every brace inside a literal is gone, the one pair outside stays.
    #[test]
    fn blanked_literals_leave_only_the_braces_of_code() {
        let src = "let a = format!(\"{addr} }}\");\n\
                   let b = '{';\n\
                   let c = r#\"}\"{\"#;\n\
                   let d = \"line one {\n  line two\";\n\
                   fn real() { inner() }\n";
        let blanked = strip(src, Literals::Blank);
        assert_eq!(blanked.matches('{').count(), 1, "{blanked}");
        assert_eq!(blanked.matches('}').count(), 1, "{blanked}");
        assert!(blanked.contains("fn real() { inner() }"));
        assert_eq!(lines(&blanked), lines(src));
        assert!(keep(src).contains("{addr}"));
    }

    #[test]
    fn a_blanked_literal_keeps_its_prefix_quotes_and_suffix() {
        assert_eq!(
            strip("b\"ab\" br#\"c\"# 'x' b'\\n'", Literals::Blank),
            "b\"  \" br#\" \"# ' ' b'  '"
        );
        assert_eq!(strip("c\"ab\" \"q\"u8", Literals::Blank), "c\"  \" \" \"u8");
    }

    /// The cases where the Python scanner is documented wrong (module docs).
    #[test]
    fn a_comment_between_tokens_stays_a_separator() {
        assert_eq!(keep("a/**/b"), "a    b");
    }

    #[test]
    fn a_raw_c_string_is_one_literal() {
        let src = "let s = cr\"a\\\";\n// gone\n";
        assert!(!keep(src).contains("gone"));
    }

    #[test]
    fn a_shebang_is_kept_as_written() {
        let src = "#!/usr/bin/env run-cargo-script\n// gone\nfn f() {}\n";
        let stripped = keep(src);
        assert!(stripped.starts_with("#!/usr/bin/env run-cargo-script\n"));
        assert!(!stripped.contains("gone"));
    }

    #[test]
    fn a_hash_before_a_quote_is_a_pound_and_a_string() {
        let src = "m!(#\"x // y\");\n// gone\n";
        let stripped = keep(src);
        assert!(stripped.contains("x // y"));
        assert!(!stripped.contains("gone"));
    }

    #[test]
    fn non_ascii_in_a_comment_keeps_the_text_valid() {
        let src = "// caf\u{e9} \u{2014} note\nfn f() {}\n";
        let stripped = keep(src);
        assert_eq!(stripped.len(), src.len());
        assert!(stripped.ends_with("\nfn f() {}\n"));
    }
}
