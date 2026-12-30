// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The attributes the readers act on: `cfg` predicates that hold only in a test build, a
//! derived trait (`Default`, `Copy`), a module's `path`.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::{Attribute, Expr, ExprLit, Lit, Meta};

use crate::shapes::Cfg;

/// Whether `attrs` hold a `#[cfg(..)]` (outer or inner) whose predicate holds only in a test
/// build ([`predicate_requires_test`]).
pub(crate) fn requires_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        match split_top(list.tokens.clone()).as_slice() {
            [predicate] => predicate_requires_test(predicate),
            _ => false,
        }
    })
}

/// The predicates of the `#[cfg(..)]` attributes among `attrs`, each as [`Cfg`] reads it.
pub(crate) fn predicates(attrs: &[Attribute]) -> Vec<Cfg> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .filter_map(|attr| match &attr.meta {
            Meta::List(list) => match split_top(list.tokens.clone()).as_slice() {
                [predicate] => Some(predicate_of(predicate)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// One `cfg` predicate read by its structure.
fn predicate_of(predicate: &[TokenTree]) -> Cfg {
    match predicate {
        [TokenTree::Ident(ident)] if ident == "test" => Cfg::Test,
        [TokenTree::Ident(ident)] => Cfg::Named(ident.to_string()),
        [TokenTree::Ident(ident), TokenTree::Punct(eq), TokenTree::Literal(value)]
            if ident == "feature" && eq.as_char() == '=' =>
        {
            match syn::parse_str::<syn::LitStr>(&value.to_string()) {
                Ok(name) => Cfg::Feature(name.value()),
                Err(_) => Cfg::Other,
            }
        }
        [TokenTree::Ident(ident), TokenTree::Group(group)]
            if group.delimiter() == Delimiter::Parenthesis =>
        {
            let args: Vec<Cfg> = split_top(group.stream())
                .iter()
                .map(|arg| predicate_of(arg))
                .collect();
            if ident == "all" {
                Cfg::All(args)
            } else if ident == "any" {
                Cfg::Any(args)
            } else if ident == "not" && args.len() == 1 {
                Cfg::Not(Box::new(args.into_iter().next().unwrap_or(Cfg::Other)))
            } else {
                Cfg::Other
            }
        }
        _ => Cfg::Other,
    }
}

/// Whether a `cfg` predicate holds ONLY in a test build: `test` itself, an `all(..)` one of
/// whose arguments requires it, or an `any(..)` every argument of which does. `not(..)`, a
/// feature and every other predicate never do. Read by the predicate's structure, so
/// `all(test, feature = "x")` is as test-only as `test`.
pub(crate) fn predicate_requires_test(predicate: &[TokenTree]) -> bool {
    match predicate {
        [TokenTree::Ident(ident)] => ident == "test",
        [TokenTree::Ident(ident), TokenTree::Group(group)]
            if group.delimiter() == Delimiter::Parenthesis =>
        {
            let args = split_top(group.stream());
            if ident == "all" {
                args.iter().any(|arg| predicate_requires_test(arg))
            } else if ident == "any" {
                !args.is_empty() && args.iter().all(|arg| predicate_requires_test(arg))
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Whether `attrs` derive `Default` in some build that is not a test build: a
/// `#[derive(.., Default, ..)]`, or a `#[cfg_attr(P, .., derive(.., Default, ..))]` whose
/// predicate does not require a test build.
pub(crate) fn derives_default(attrs: &[Attribute]) -> bool {
    derives(attrs, "Default")
}

/// Whether `attrs` mark the type `#[repr(transparent)]`: its one field under another name.
pub(crate) fn repr_transparent(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| match &attr.meta {
        Meta::List(list) if attr.path().is_ident("repr") => list
            .tokens
            .clone()
            .into_iter()
            .any(|t| matches!(t, TokenTree::Ident(ident) if ident == "transparent")),
        _ => false,
    })
}

/// Whether `attrs` derive the trait `name` in some build that is not a test build, read as
/// [`derives_default`] reads `Default`.
pub(crate) fn derives(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|attr| {
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        if attr.path().is_ident("derive") {
            return names_trait(list.tokens.clone(), name);
        }
        if !attr.path().is_ident("cfg_attr") {
            return false;
        }
        let parts = split_top(list.tokens.clone());
        let Some((predicate, applied)) = parts.split_first() else {
            return false;
        };
        !predicate_requires_test(predicate)
            && applied.iter().any(|part| match part.as_slice() {
                [TokenTree::Ident(ident), TokenTree::Group(group)] => {
                    ident == "derive" && names_trait(group.stream(), name)
                }
                _ => false,
            })
    })
}

/// The file a `#[path = ".."]` attribute names, as written.
pub(crate) fn path_attr(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| match &attr.meta {
        Meta::NameValue(nv) if nv.path.is_ident("path") => match &nv.value {
            Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            }) => Some(s.value()),
            _ => None,
        },
        _ => None,
    })
}

/// Whether a derive list names the trait `name` (bare or as a path's last segment).
fn names_trait(tokens: TokenStream, name: &str) -> bool {
    tokens
        .into_iter()
        .any(|tt| matches!(&tt, TokenTree::Ident(ident) if ident == name))
}

/// `tokens` split at their top-level commas, empty parts left out.
fn split_top(tokens: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut parts = vec![Vec::new()];
    for tt in tokens {
        match &tt {
            TokenTree::Punct(p) if p.as_char() == ',' => parts.push(Vec::new()),
            _ => parts.last_mut().expect("parts starts non-empty").push(tt),
        }
    }
    parts.retain(|part| !part.is_empty());
    parts
}

#[cfg(test)]
mod tests {
    use super::{derives_default, path_attr, requires_test};
    use syn::Attribute;

    fn attrs(src: &str) -> Vec<Attribute> {
        let item: syn::ItemStruct = syn::parse_str(&format!("{src} struct S;")).unwrap();
        item.attrs
    }

    #[test]
    fn a_predicate_that_holds_only_in_a_test_build_is_test() {
        for src in [
            "#[cfg(test)]",
            "#[cfg(all(test, feature = \"x\"))]",
            "#[cfg(all(\n    test,\n    feature = \"x\",\n))]",
            "#[cfg(any(test, all(test, unix)))]",
            "#[doc = \"x\"] #[cfg(test)]",
        ] {
            assert!(requires_test(&attrs(src)), "{src}");
        }
    }

    #[test]
    fn a_predicate_that_holds_in_another_build_is_not_test() {
        for src in [
            "#[cfg(not(test))]",
            "#[cfg(any(test, feature = \"x\"))]",
            "#[cfg(any())]",
            "#[cfg(all())]",
            "#[cfg(feature = \"test\")]",
            "#[cfg_attr(test, derive(Debug))]",
            "#[derive(Debug)]",
        ] {
            assert!(!requires_test(&attrs(src)), "{src}");
        }
    }

    #[test]
    fn a_derived_default_is_read_unless_only_a_test_build_derives_it() {
        assert!(derives_default(&attrs("#[derive(Debug, Default)]")));
        assert!(derives_default(&attrs("#[derive(core::default::Default)]")));
        assert!(derives_default(&attrs(
            "#[cfg_attr(not(feature = \"q\"), derive(Default))]"
        )));
        assert!(derives_default(&attrs(
            "#[cfg_attr(any(test, feature = \"t\"), derive(Default))]"
        )));
        assert!(!derives_default(&attrs(
            "#[cfg_attr(test, derive(Default))]"
        )));
        assert!(!derives_default(&attrs("#[derive(Debug, Clone)]")));
        assert!(!derives_default(&attrs("#[derive(SmartDefault)]")));
    }

    #[test]
    fn a_path_attribute_names_its_file() {
        assert_eq!(
            path_attr(&attrs("#[path = \"x/y.rs\"]")),
            Some("x/y.rs".into())
        );
        assert_eq!(path_attr(&attrs("#[cfg(test)]")), None);
    }
}
