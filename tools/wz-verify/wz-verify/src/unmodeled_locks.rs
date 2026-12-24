// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The locks of `std::sync` where the model checker of `wz-host-sync` searches, which it does not
//! see: a take of one is no point where another thread may run, so the search never tries the orders
//! around it, and a wait on one blocks the run's one running thread for good.
//!
//! `host_test_rule_gate` counts them. Two places are read: the test code of a file that names the
//! checker, and the hooks a `cfg` of `test` puts into a product file of a crate the checker can be
//! built into, which every test of the crate runs through. A lock a searched test reaches in any
//! other file is not seen.
//!
//! The reading is of the tokens and not of the grammar: a `cfg` stands on a field, a statement, an
//! arm or an item alike, and a macro's input is read as the rest is.

use std::borrow::Cow;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::gates::host_test_rule_gate::{aliases_of, names_test, Aliases};

/// The names of `std::sync` that block a thread or wake one.
const LOCKS: [&str; 5] = ["Mutex", "Condvar", "Barrier", "RwLock", "mpsc"];

/// Items in which a comma ends nothing.
const ITEMS: [&str; 16] = [
    "async",
    "const",
    "enum",
    "extern",
    "fn",
    "impl",
    "let",
    "macro_rules",
    "mod",
    "static",
    "struct",
    "trait",
    "type",
    "union",
    "unsafe",
    "use",
];

/// Whether a manifest builds its crate over the checker under a feature of its own.
pub(crate) fn builds_checker(manifest: &str) -> bool {
    ["\"wz-host-sync/model\"", "\"wz-host-sync?/model\""]
        .iter()
        .any(|feature| manifest.contains(feature))
}

/// The line of each lock of `std::sync` named where a search runs, a `use` naming none. `whole`:
/// all of the file is test code. `modelled`: its crate can be built over the checker.
pub(crate) fn sites(text: &str, whole: bool, modelled: bool) -> Vec<usize> {
    // What does not lex does not parse either, and the reader of the grammar says so.
    let Ok(tokens) = text.parse::<TokenStream>() else {
        return Vec::new();
    };
    let searched = names_checker(tokens.clone());
    let mut walker = Walker {
        hooks_only: !searched,
        lines: Vec::new(),
    };
    if searched || (modelled && !whole) {
        walker.walk(tokens, &Aliases::new(), true, whole);
    }
    walker.lines
}

fn is_punct(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

fn is_ident(token: Option<&TokenTree>, name: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if ident == name)
}

/// The group at `at`, where it has this delimiter.
fn group(tokens: &[TokenTree], at: usize, delimiter: Delimiter) -> Option<TokenStream> {
    match tokens.get(at) {
        Some(TokenTree::Group(g)) if g.delimiter() == delimiter => Some(g.stream()),
        _ => None,
    }
}

/// Whether `wz_host_sync::model` is named, in a path or in a group of a `use`.
fn names_checker(tokens: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    tokens.iter().enumerate().any(|(n, token)| match token {
        TokenTree::Ident(ident) if ident == "wz_host_sync" => {
            let path = is_punct(tokens.get(n + 1), ':') && is_punct(tokens.get(n + 2), ':');
            let grouped = group(&tokens, n + 3, Delimiter::Brace)
                .is_some_and(|names| names.into_iter().any(|t| is_ident(Some(&t), "model")));
            path && (grouped || is_ident(tokens.get(n + 3), "model"))
        }
        TokenTree::Group(g) => names_checker(g.stream()),
        _ => false,
    })
}

/// What a `cfg` before an item says of it.
#[derive(Clone, Copy, Default)]
struct Gated {
    test: bool,
    /// No build with the checker holds it.
    unsearched: bool,
}

/// Whether a `cfg` holds only without the feature `model`: `not(feature = "model")`, alone or one
/// of an `all`.
fn without_checker(tokens: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    tokens.iter().enumerate().any(|(n, token)| {
        let Some(held) = group(&tokens, n + 1, Delimiter::Parenthesis) else {
            return false;
        };
        let words = || held.to_string().split_whitespace().collect::<String>();
        (is_ident(Some(token), "not") && words() == "feature=\"model\"")
            || (is_ident(Some(token), "all") && without_checker(held))
    })
}

/// The attributes that start at `at`, and where they end.
fn attributes(tokens: &[TokenTree], mut at: usize) -> (Gated, usize) {
    let mut gated = Gated::default();
    while is_punct(tokens.get(at), '#') {
        let Some(attribute) = group(tokens, at + 1, Delimiter::Bracket) else {
            break;
        };
        let words: Vec<TokenTree> = attribute.into_iter().collect();
        if is_ident(words.first(), "cfg") {
            if let Some(cfg) = group(&words, 1, Delimiter::Parenthesis) {
                gated.test |= names_test(cfg.clone(), false);
                gated.unsearched |= without_checker(cfg);
            }
        }
        at += 2;
    }
    (gated, at)
}

/// The first word of an item after its visibility, with where it stands.
fn head(tokens: &[TokenTree]) -> Option<(usize, String)> {
    let mut at = 0;
    if is_ident(tokens.first(), "pub") {
        at = 1 + usize::from(group(tokens, 1, Delimiter::Parenthesis).is_some());
    }
    match tokens.get(at) {
        Some(TokenTree::Ident(ident)) => Some((at, ident.to_string())),
        _ => None,
    }
}

/// How many tokens the item, field, arm or statement that starts here has.
fn length(tokens: &[TokenTree]) -> usize {
    let (at, word) = head(tokens).unwrap_or_default();
    let item = ITEMS.contains(&word.as_str());
    let to_semicolon = match word.as_str() {
        "const" => !is_ident(tokens.get(at + 1), "fn") && !is_ident(tokens.get(at + 1), "unsafe"),
        "let" | "static" | "type" | "use" => true,
        _ => false,
    };
    let mut angles = 0usize;
    for (n, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Punct(p) => match p.as_char() {
                ';' => return n + 1,
                ',' if angles == 0 && !item => return n + 1,
                '<' => angles += 1,
                '>' if n > 0
                    && !is_punct(tokens.get(n - 1), '-')
                    && !is_punct(tokens.get(n - 1), '=') =>
                {
                    angles = angles.saturating_sub(1);
                }
                _ => {}
            },
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace && !to_semicolon => {
                return n + 1
            }
            _ => {}
        }
    }
    tokens.len()
}

/// A path with its first name replaced by what a scope binds it to.
fn resolved(path: &[String], scope: &Aliases) -> Vec<String> {
    match path.split_first() {
        Some((first, rest)) => match scope.get(first) {
            Some(whole) => whole.iter().chain(rest).cloned().collect(),
            None => path.to_vec(),
        },
        None => Vec::new(),
    }
}

/// The names in scope among `tokens`: what a block's own `use`s bind over the names around it, or a
/// module's alone, which takes from the module around it what it names of `super`.
fn scope_of<'s>(tokens: &[TokenTree], outer: &'s Aliases, module: bool) -> Cow<'s, Aliases> {
    let mut scope = if module {
        Cow::Owned(Aliases::new())
    } else {
        Cow::Borrowed(outer)
    };
    let mut at = 0;
    while at < tokens.len() {
        let (gated, start) = attributes(tokens, at);
        let rest = &tokens[start..];
        let Some((word, _)) = head(rest).filter(|(_, word)| word == "use") else {
            at = start.max(at + 1);
            continue;
        };
        let end = start + length(rest);
        at = end;
        let written: TokenStream = tokens[start + word..end].iter().cloned().collect();
        let Ok(item) = syn::parse2::<syn::ItemUse>(written.clone()) else {
            continue;
        };
        if gated.unsearched {
            continue;
        }
        let mut bound = Aliases::new();
        aliases_of(&item.tree, &mut Vec::new(), &mut bound);
        let words: String = written.to_string().split_whitespace().collect();
        if module && words == "usesuper::*;" {
            for (name, path) in outer {
                scope
                    .to_mut()
                    .entry(name.clone())
                    .or_insert_with(|| path.clone());
            }
        }
        for (name, path) in bound {
            let path = match path.split_first() {
                Some((first, rest)) if first == "super" && module => resolved(rest, outer),
                _ => path,
            };
            scope.to_mut().insert(name, path);
        }
    }
    scope
}

struct Walker {
    /// The file names no checker, so its test modules search nothing and its hooks alone count.
    hooks_only: bool,
    lines: Vec<usize>,
}

impl Walker {
    /// The tokens of a file, a module or any other group.
    fn walk(&mut self, tokens: TokenStream, outer: &Aliases, module: bool, counted: bool) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let scope = scope_of(&tokens, outer, module);
        self.read(&tokens, &scope, counted);
    }

    fn read(&mut self, tokens: &[TokenTree], scope: &Aliases, counted: bool) {
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            match token {
                TokenTree::Punct(p) if p.as_char() == '#' => {
                    let (gated, start) = attributes(tokens, at);
                    let rest = &tokens[start..];
                    at = start.max(at + 1);
                    if !gated.test && !gated.unsearched {
                        continue;
                    }
                    let item = &rest[..length(rest)];
                    let module = head(item).is_some_and(|(_, word)| word == "mod");
                    if !gated.unsearched && !(self.hooks_only && module) {
                        self.read(item, scope, true);
                    }
                    at = start + item.len();
                }
                TokenTree::Ident(ident) if ident == "use" => at += length(&tokens[at..]),
                TokenTree::Ident(ident) if ident == "mod" => {
                    if let Some(inner) = group(tokens, at + 2, Delimiter::Brace) {
                        self.walk(inner, scope, true, counted);
                        at += 3;
                    } else {
                        at += 1;
                    }
                }
                TokenTree::Ident(ident) => {
                    let mut path = vec![ident.to_string()];
                    let mut end = at + 1;
                    while is_punct(tokens.get(end), ':') && is_punct(tokens.get(end + 1), ':') {
                        let Some(TokenTree::Ident(next)) = tokens.get(end + 2) else {
                            break;
                        };
                        path.push(next.to_string());
                        end += 3;
                    }
                    let path = resolved(&path, scope);
                    let lock = matches!(path.as_slice(), [std, sync, name, ..]
                        if std == "std" && sync == "sync" && LOCKS.contains(&name.as_str()));
                    // After a point it is a field's or a method's name.
                    let member = at > 0 && is_punct(tokens.get(at - 1), '.');
                    if counted && lock && !member {
                        self.lines.push(ident.span().start().line);
                    }
                    at = end;
                }
                TokenTree::Group(g) => {
                    self.walk(g.stream(), scope, false, counted);
                    at += 1;
                }
                _ => at += 1,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{builds_checker, sites};

    #[test]
    fn unmodeled_locks_are_counted_in_the_tests_of_a_file_that_names_the_checker() {
        let body = "fn t() { let _ = std::sync::Mutex::new(0); }\n";
        let direct = format!("{body}fn s() {{ wz_host_sync::model::check(|| ()); }}\n");
        let grouped = format!("use wz_host_sync::{{model, Mutex}};\n{body}");
        assert!(sites(body, true, true).is_empty());
        assert_eq!(sites(&direct, true, false), [1]);
        assert_eq!(sites(&grouped, true, false), [2]);
        assert!(
            sites(&direct, false, true).is_empty(),
            "product code is no test"
        );
    }

    #[test]
    fn unmodeled_locks_are_counted_in_the_hooks_of_a_crate_built_over_the_checker() {
        let text = "struct S {\n #[cfg(test)]\n a: std::sync::Mutex<Map<u8, u8>>,\n \
                    b: std::sync::Mutex<u8>,\n}\n#[cfg(test)]\nmod tests {\n \
                    fn t() { std::sync::Barrier::new(2); }\n}\n";
        assert_eq!(sites(text, false, true), [3]);
        assert!(sites(text, false, false).is_empty());
        let searched = format!("{text}#[cfg(test)]\nuse wz_host_sync::model::check;\n");
        assert_eq!(sites(&searched, false, true), [3, 8]);
    }

    #[test]
    fn unmodeled_locks_read_the_name_each_scope_binds() {
        let text = "use wz_host_sync::model;\nuse std::sync::Mutex as Held;\n\
                    mod a { use wz_host_sync::Mutex; fn t() { Mutex::new(0); } }\n\
                    mod b { use super::Held; fn t() { Held::new(0); } }\n\
                    mod c { use super::*; fn t() { Held::new(0); } }\n\
                    mod d { fn t() { Held::new(0); } }\n\
                    fn t() { use std::sync::mpsc; mpsc::channel(); }\n\
                    fn u() { mpsc::channel(); x.Held; std::sync::Arc::new(0); }\n";
        assert_eq!(sites(text, true, false), [4, 5, 7]);
    }

    #[test]
    fn unmodeled_locks_leave_out_what_no_searched_build_holds() {
        let text = "use wz_host_sync::model;\n\
                    #[cfg(not(feature = \"model\"))]\nuse std::sync::Mutex;\n\
                    #[cfg(all(test, not(feature = \"model\")))]\n\
                    fn f() where u8: Copy, { std::sync::Mutex::new(0); }\n\
                    fn t() { Mutex::new(0); std::sync::RwLock::new(0); }\n\
                    #[cfg(any(not(feature = \"model\"), unix))]\n\
                    fn g() { std::sync::Condvar::new(); }\n";
        assert_eq!(sites(text, true, false), [6, 8]);
    }

    #[test]
    fn unmodeled_locks_know_the_crates_the_checker_is_built_into() {
        assert!(builds_checker("model = [\"wz-host-sync?/model\"]"));
        assert!(builds_checker("model = [\"wz-host-sync/model\"]"));
        assert!(!builds_checker(
            "# `wz-host-sync`'s `model`\nstd = [\"wz-host-sync/alloc\"]"
        ));
    }
}
