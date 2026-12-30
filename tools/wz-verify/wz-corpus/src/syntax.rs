// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a file declares, read by the grammar (`syn`): its items and the span each covers, its
//! structs and their fields, the spans that exist only in a test build, its out-of-line module
//! declarations.
//!
//! The Python readers this replaces (`policy_read_gate.item_spans`, `struct_fields`,
//! `subsystem_spawn_gate.cfg_test_spans`, `cfg_test_mod_decls`) find these with regular
//! expressions and bracket counting over the stripped text. Where the grammar and they disagree
//! the grammar is the language's answer; the cases are listed in `tools/wz-verify/README.md`.

use std::ops::Range;
use std::str::FromStr;

use proc_macro2::{Span, TokenStream, TokenTree};
use serde::{Deserialize, Serialize};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, Field, FieldValue, Fields, ForeignItem, Ident, ImplItem, Item, Local,
    Macro, PathArguments, StmtMacro, TraitItem, Type, Variant,
};

use crate::cfg;
use crate::shapes::Cfg;

/// An item a read can be in: a `fn` with a body, a `const`, a `static` or a `type`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSpan {
    /// From its `fn`, `const`, `static` or `type` keyword to the end of its closing `}` or
    /// its `;`.
    pub span: Range<usize>,
    /// Its name; `_` for `const _`.
    pub name: String,
}

/// A struct and its fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructDef {
    pub name: String,
    /// The offset of its name.
    pub name_at: usize,
    /// Whether some build that is not a test build derives `Default` for it.
    pub derives_default: bool,
    pub fields: Vec<StructField>,
}

/// A field of a struct.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructField {
    /// Its name, or its position in a tuple struct.
    pub name: String,
    /// The type it names when that is a path whose last segment takes no generic arguments
    /// (`KeySet`, `crate::policy::KeySet`): that segment. None for any other type.
    pub type_name: Option<String>,
    /// Whether the field exists only in a test build.
    pub test_only: bool,
}

/// An out-of-line module declaration, `mod <name>;`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDecl {
    pub name: String,
    /// The file its `#[path = ".."]` names, as written.
    pub path: Option<String>,
    /// The inline modules it is declared inside, outermost first, each named by its directory.
    pub inline: Vec<String>,
    /// The same, each by its name.
    pub chain: Vec<String>,
    /// Whether the declaration exists only in a test build: it, or a node it is inside, is
    /// under a `cfg` that requires one.
    pub test_only: bool,
    /// The `cfg` predicates of the declaration and of the inline modules it is inside: the
    /// module is in a build where every one holds.
    pub cfg: Vec<Cfg>,
}

/// An inline module, `mod <name> { .. }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineMod {
    /// The names of the inline modules that hold it and its own, outermost first.
    pub chain: Vec<String>,
    /// From its first attribute to its closing `}`.
    pub span: Range<usize>,
    /// The `cfg` predicates on it, those of the modules that hold it left out.
    pub cfg: Vec<Cfg>,
}

/// What a file declares. Every offset is a byte offset into the file's text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Syntax {
    items: Vec<ItemSpan>,
    structs: Vec<StructDef>,
    test_spans: Vec<Range<usize>>,
    mods: Vec<ModDecl>,
    inline_mods: Vec<InlineMod>,
}

impl Syntax {
    /// `text` read as a file of items, or, failing that, as the statements or expression a file
    /// that another `include!`s holds. The error names the line the grammar stopped at.
    pub fn parse(text: &str) -> Result<Syntax, String> {
        let prepared = neutralize_preamble(text);
        let mut collector = Collector::default();
        let parsed = collector.read(&prepared);
        // Every span is a byte range now; the thread's map from spans to the text is let go of,
        // so a process reading thousands of files holds one file's map at a time.
        proc_macro2::extra::invalidate_current_thread_spans();
        parsed?;
        Ok(collector.syntax)
    }

    /// What [`Syntax::parse`] reads of a text whose file is `file`, where the text is read as it is
    /// written ([`as_written`]).
    pub(crate) fn of_file(file: &syn::File) -> Syntax {
        let mut collector = Collector::default();
        collector.visit_file(file);
        collector.syntax
    }

    /// Every item, in the order of the text.
    pub fn items(&self) -> &[ItemSpan] {
        &self.items
    }

    /// The innermost item whose span holds `pos`.
    pub fn enclosing_item(&self, pos: usize) -> Option<&ItemSpan> {
        self.items
            .iter()
            .filter(|item| item.span.contains(&pos))
            .max_by_key(|item| item.span.start)
    }

    /// Every struct, in the order of the text.
    pub fn structs(&self) -> &[StructDef] {
        &self.structs
    }

    /// The spans of every node that exists only in a test build.
    pub fn test_spans(&self) -> &[Range<usize>] {
        &self.test_spans
    }

    /// Whether `pos` is inside a node that exists only in a test build.
    pub fn in_test(&self, pos: usize) -> bool {
        self.test_spans.iter().any(|span| span.contains(&pos))
    }

    /// Every out-of-line module declaration.
    pub fn mod_decls(&self) -> &[ModDecl] {
        &self.mods
    }

    /// Every inline module, in the order of the text: one before those it holds.
    pub fn inline_mods(&self) -> &[InlineMod] {
        &self.inline_mods
    }
}

/// `text` with a byte order mark and a shebang line turned into spaces, so the grammar reads it
/// from its first byte and every span is an offset into `text`.
fn neutralize_preamble(text: &str) -> std::borrow::Cow<'_, str> {
    let mut cut = 0;
    if text.starts_with('\u{feff}') {
        cut = '\u{feff}'.len_utf8();
    }
    if let Some(shebang) = ra_ap_rustc_lexer::strip_shebang(&text[cut..]) {
        cut += shebang;
    }
    if cut == 0 {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(" ".repeat(cut) + &text[cut..])
    }
}

/// Whether the grammar reads `text` itself: it opens with no byte order mark and no shebang line.
pub(crate) fn as_written(text: &str) -> bool {
    matches!(neutralize_preamble(text), std::borrow::Cow::Borrowed(_))
}

#[derive(Default)]
struct Collector {
    syntax: Syntax,
    /// The inline modules the visit is inside, each named by its directory.
    inline: Vec<String>,
    /// The same, each by its name.
    chain: Vec<String>,
    /// The `cfg` predicates of the inline modules the visit is inside.
    cfgs: Vec<Cfg>,
    /// How many test-only nodes the visit is inside.
    in_test: usize,
}

impl Collector {
    fn read(&mut self, text: &str) -> Result<(), String> {
        let file_error = match syn::parse_file(text) {
            Ok(file) => {
                self.visit_file(&file);
                return Ok(());
            }
            Err(e) => e,
        };
        let stmts = TokenStream::from_str(text)
            .ok()
            .and_then(|tokens| syn::Block::parse_within.parse2(tokens).ok());
        match stmts {
            Some(stmts) => {
                for stmt in &stmts {
                    self.visit_stmt(stmt);
                }
                Ok(())
            }
            None => Err(format!(
                "line {}: {file_error}",
                file_error.span().start().line
            )),
        }
    }

    fn push_item(&mut self, start: Span, end: Span, name: &Ident) {
        self.syntax.items.push(ItemSpan {
            span: start.byte_range().start..end.byte_range().end,
            name: name.to_string(),
        });
    }

    /// Enter `node` as test-only when `attrs` say so; the returned flag is handed to [`leave`].
    fn enter<T: Spanned + ?Sized>(&mut self, attrs: &[Attribute], node: &T) -> bool {
        if !cfg::requires_test(attrs) {
            return false;
        }
        self.syntax.test_spans.push(node.span().byte_range());
        self.in_test += 1;
        true
    }

    fn leave(&mut self, entered: bool) {
        if entered {
            self.in_test -= 1;
        }
    }

    /// A macro's body read as items, or else as statements, so what a `thread_local!` or a
    /// harness macro declares is read as the expansion will hold it. A body that is neither (a
    /// `macro_rules!` template, a DSL) declares nothing this reader can name.
    fn read_macro_body(&mut self, tokens: &TokenStream) {
        if !may_declare(tokens.clone()) {
            return;
        }
        if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
            let entered = self.enter(&file.attrs, &file);
            for item in &file.items {
                self.visit_item(item);
            }
            self.leave(entered);
        } else if let Ok(stmts) = syn::Block::parse_within.parse2(tokens.clone()) {
            for stmt in &stmts {
                self.visit_stmt(stmt);
            }
        }
    }
}

/// Whether `tokens` hold a keyword that declares something, or an attribute.
fn may_declare(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|tt| match tt {
        TokenTree::Ident(ident) => {
            matches!(
                ident.to_string().as_str(),
                "fn" | "const" | "static" | "type" | "struct" | "mod"
            )
        }
        TokenTree::Punct(p) => p.as_char() == '#',
        TokenTree::Group(group) => may_declare(group.stream()),
        TokenTree::Literal(_) => false,
    })
}

/// The type a field names when it is a path whose last segment takes no generic arguments.
fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => {
            let segment = path.path.segments.last()?;
            matches!(segment.arguments, PathArguments::None).then(|| segment.ident.to_string())
        }
        Type::Group(group) => last_segment(&group.elem),
        _ => None,
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_file(&mut self, file: &'ast syn::File) {
        let entered = self.enter(&file.attrs, file);
        visit::visit_file(self, file);
        self.leave(entered);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        let entered = self.enter(item_attrs(item), item);
        visit::visit_item(self, item);
        self.leave(entered);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        let entered = self.enter(impl_item_attrs(item), item);
        visit::visit_impl_item(self, item);
        self.leave(entered);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        let entered = self.enter(trait_item_attrs(item), item);
        visit::visit_trait_item(self, item);
        self.leave(entered);
    }

    fn visit_foreign_item(&mut self, item: &'ast ForeignItem) {
        let entered = self.enter(foreign_item_attrs(item), item);
        visit::visit_foreign_item(self, item);
        self.leave(entered);
    }

    fn visit_local(&mut self, local: &'ast Local) {
        let entered = self.enter(&local.attrs, local);
        visit::visit_local(self, local);
        self.leave(entered);
    }

    fn visit_stmt_macro(&mut self, stmt: &'ast StmtMacro) {
        let entered = self.enter(&stmt.attrs, stmt);
        visit::visit_stmt_macro(self, stmt);
        self.leave(entered);
    }

    fn visit_field(&mut self, field: &'ast Field) {
        let entered = self.enter(&field.attrs, field);
        visit::visit_field(self, field);
        self.leave(entered);
    }

    fn visit_variant(&mut self, variant: &'ast Variant) {
        let entered = self.enter(&variant.attrs, variant);
        visit::visit_variant(self, variant);
        self.leave(entered);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        let entered = self.enter(&arm.attrs, arm);
        visit::visit_arm(self, arm);
        self.leave(entered);
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        let entered = self.enter(&field.attrs, field);
        visit::visit_field_value(self, field);
        self.leave(entered);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        let entered = self.enter(expr_attrs(expr), expr);
        visit::visit_expr(self, expr);
        self.leave(entered);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.push_item(
            item.sig.fn_token.span,
            item.block.brace_token.span.close(),
            &item.sig.ident,
        );
        visit::visit_item_fn(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.push_item(
            item.sig.fn_token.span,
            item.block.brace_token.span.close(),
            &item.sig.ident,
        );
        visit::visit_impl_item_fn(self, item);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        if let Some(block) = &item.default {
            self.push_item(
                item.sig.fn_token.span,
                block.brace_token.span.close(),
                &item.sig.ident,
            );
        }
        visit::visit_trait_item_fn(self, item);
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.push_item(item.const_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_item_const(self, item);
    }

    fn visit_impl_item_const(&mut self, item: &'ast syn::ImplItemConst) {
        self.push_item(item.const_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_impl_item_const(self, item);
    }

    fn visit_trait_item_const(&mut self, item: &'ast syn::TraitItemConst) {
        self.push_item(item.const_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_trait_item_const(self, item);
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.push_item(
            item.static_token.span,
            item.semi_token.spans[0],
            &item.ident,
        );
        visit::visit_item_static(self, item);
    }

    fn visit_foreign_item_static(&mut self, item: &'ast syn::ForeignItemStatic) {
        self.push_item(
            item.static_token.span,
            item.semi_token.spans[0],
            &item.ident,
        );
        visit::visit_foreign_item_static(self, item);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        self.push_item(item.type_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_item_type(self, item);
    }

    fn visit_impl_item_type(&mut self, item: &'ast syn::ImplItemType) {
        self.push_item(item.type_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_impl_item_type(self, item);
    }

    fn visit_trait_item_type(&mut self, item: &'ast syn::TraitItemType) {
        self.push_item(item.type_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_trait_item_type(self, item);
    }

    fn visit_foreign_item_type(&mut self, item: &'ast syn::ForeignItemType) {
        self.push_item(item.type_token.span, item.semi_token.spans[0], &item.ident);
        visit::visit_foreign_item_type(self, item);
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        let field = |name: String, f: &Field| StructField {
            name,
            type_name: last_segment(&f.ty),
            test_only: cfg::requires_test(&f.attrs),
        };
        let fields = match &item.fields {
            Fields::Named(named) => named
                .named
                .iter()
                .map(|f| {
                    let name = f.ident.as_ref().map(Ident::to_string).unwrap_or_default();
                    field(name, f)
                })
                .collect(),
            Fields::Unnamed(unnamed) => unnamed
                .unnamed
                .iter()
                .enumerate()
                .map(|(index, f)| field(index.to_string(), f))
                .collect(),
            Fields::Unit => Vec::new(),
        };
        self.syntax.structs.push(StructDef {
            name: item.ident.to_string(),
            name_at: item.ident.span().byte_range().start,
            derives_default: cfg::derives_default(&item.attrs),
            fields,
        });
        visit::visit_item_struct(self, item);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        let path = cfg::path_attr(&item.attrs);
        if item.content.is_none() {
            let mut cfg = self.cfgs.clone();
            cfg.extend(cfg::predicates(&item.attrs));
            self.syntax.mods.push(ModDecl {
                name: item.ident.unraw().to_string(),
                path,
                inline: self.inline.clone(),
                chain: self.chain.clone(),
                test_only: self.in_test > 0,
                cfg,
            });
            visit::visit_item_mod(self, item);
            return;
        }
        let name = item.ident.unraw().to_string();
        let own = cfg::predicates(&item.attrs);
        self.chain.push(name.clone());
        self.syntax.inline_mods.push(InlineMod {
            chain: self.chain.clone(),
            span: item.span().byte_range(),
            cfg: own.clone(),
        });
        self.inline.push(path.unwrap_or(name));
        let outer = self.cfgs.len();
        self.cfgs.extend(own);
        visit::visit_item_mod(self, item);
        self.cfgs.truncate(outer);
        self.inline.pop();
        self.chain.pop();
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        visit::visit_macro(self, mac);
        self.read_macro_body(&mac.tokens);
    }
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(i) => &i.attrs,
        ImplItem::Fn(i) => &i.attrs,
        ImplItem::Type(i) => &i.attrs,
        ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(i) => &i.attrs,
        TraitItem::Fn(i) => &i.attrs,
        TraitItem::Type(i) => &i.attrs,
        TraitItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(i) => &i.attrs,
        ForeignItem::Static(i) => &i.attrs,
        ForeignItem::Type(i) => &i.attrs,
        ForeignItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Array(e) => &e.attrs,
        Expr::Assign(e) => &e.attrs,
        Expr::Async(e) => &e.attrs,
        Expr::Await(e) => &e.attrs,
        Expr::Binary(e) => &e.attrs,
        Expr::Block(e) => &e.attrs,
        Expr::Break(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::Cast(e) => &e.attrs,
        Expr::Closure(e) => &e.attrs,
        Expr::Const(e) => &e.attrs,
        Expr::Continue(e) => &e.attrs,
        Expr::Field(e) => &e.attrs,
        Expr::ForLoop(e) => &e.attrs,
        Expr::Group(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Index(e) => &e.attrs,
        Expr::Infer(e) => &e.attrs,
        Expr::Let(e) => &e.attrs,
        Expr::Lit(e) => &e.attrs,
        Expr::Loop(e) => &e.attrs,
        Expr::Macro(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::MethodCall(e) => &e.attrs,
        Expr::Paren(e) => &e.attrs,
        Expr::Path(e) => &e.attrs,
        Expr::Range(e) => &e.attrs,
        Expr::RawAddr(e) => &e.attrs,
        Expr::Reference(e) => &e.attrs,
        Expr::Repeat(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        Expr::Struct(e) => &e.attrs,
        Expr::Try(e) => &e.attrs,
        Expr::TryBlock(e) => &e.attrs,
        Expr::Tuple(e) => &e.attrs,
        Expr::Unary(e) => &e.attrs,
        Expr::Unsafe(e) => &e.attrs,
        Expr::While(e) => &e.attrs,
        Expr::Yield(e) => &e.attrs,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{Cfg, InlineMod, Syntax};

    fn parse(text: &str) -> Syntax {
        Syntax::parse(text).expect("the fixture parses")
    }

    /// The item names of `text` at each `@` it marks, the marks taken out first.
    fn items_at(marked: &str) -> Vec<String> {
        let text = marked.replace('@', "");
        let syntax = parse(&text);
        let mut names = Vec::new();
        // Each mark before this one moved it one byte on.
        for (shift, (i, _)) in marked.match_indices('@').enumerate() {
            let at = i - shift;
            names.push(
                syntax
                    .enclosing_item(at)
                    .map_or("<module>".to_string(), |item| item.name.clone()),
            );
        }
        names
    }

    #[test]
    fn a_position_is_in_its_innermost_item() {
        let names = items_at(
            "pub fn outer() {\n    static CELL: u8 = @0;\n    let _ = @x;\n}\n\
             const FOLD: bool = {\n    let p = @y;\n    true\n};\n\
             pub fn generic<const N: usize>(s: &'static str) -> usize {\n    @N\n}\n\
             impl X for A {\n    fn fmt(&self) {@}\n    type T = @u8;\n}\n\
             const _: () = @();\n\
             trait B {\n    fn d() { @ }\n    fn e();\n}\n\
             @use x::y;\n",
        );
        assert_eq!(
            names,
            ["CELL", "outer", "FOLD", "generic", "fmt", "T", "_", "d", "<module>"]
        );
    }

    #[test]
    fn a_fn_spans_from_its_keyword_to_its_closing_brace() {
        let text = "pub unsafe fn f() -> u8 { 1 }\n";
        let syntax = parse(text);
        let item = &syntax.items()[0];
        assert_eq!(&text[item.span.clone()], "fn f() -> u8 { 1 }");
    }

    #[test]
    fn a_macro_body_of_items_declares_them() {
        let names = items_at(
            "thread_local! {\n    static SLOT: u8 = @0;\n}\n\
             fuzz_target!(|data: &[u8]| {\n    fn inner() { @ }\n});\n\
             macro_rules! m { ($x:ident) => { fn $x() { @ } } }\n",
        );
        assert_eq!(names, ["SLOT", "inner", "<module>"]);
    }

    #[test]
    fn test_only_nodes_are_spans_of_their_own() {
        let text = "#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n\
                    struct A {\n    #[cfg(test)]\n    x: u8,\n    y: u8,\n}\n\
                    fn after() { live(); }\n\
                    fn body() {\n    #[cfg(all(test, unix))]\n    let z = 1;\n    live();\n}\n\
                    #[cfg(not(test))]\nfn production() {}\n";
        let syntax = parse(text);
        let at = |needle: &str| text.find(needle).unwrap();
        assert!(syntax.in_test(at("fn t()")));
        assert!(syntax.in_test(at("x: u8")));
        assert!(!syntax.in_test(at("y: u8")));
        assert!(!syntax.in_test(at("fn after")));
        assert!(syntax.in_test(at("let z")));
        assert!(!syntax.in_test(at("live();\n}")));
        assert!(!syntax.in_test(at("fn production")));
    }

    #[test]
    fn an_inner_test_cfg_makes_the_file_test_only() {
        let text = "#![cfg(test)]\nfn t() {}\n";
        assert!(parse(text).in_test(text.find("fn t").unwrap()));
    }

    #[test]
    fn a_struct_names_its_fields_types_and_derive() {
        let text = "#[derive(Debug, Default)]\npub struct Derived {\n\
                    #[cfg(feature = \"x\")]\n    pub keys: crate::policy::KeySet,\n\
                    pub hook: Box<dyn Fn(u8) -> u8>,\n    #[cfg(test)]\n    seen: KeySet,\n}\n\
                    pub struct Wrapped(pub KeySet, Option<KeySet>);\n";
        let syntax = parse(text);
        let derived = &syntax.structs()[0];
        assert_eq!(derived.name, "Derived");
        assert_eq!(derived.name_at, text.find("Derived").unwrap());
        assert!(derived.derives_default);
        let fields: Vec<_> = derived
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.type_name.as_deref(), f.test_only))
            .collect();
        assert_eq!(
            fields,
            [
                ("keys", Some("KeySet"), false),
                ("hook", None, false),
                ("seen", Some("KeySet"), true)
            ]
        );
        let wrapped = &syntax.structs()[1];
        assert!(!wrapped.derives_default);
        assert_eq!(wrapped.fields[0].name, "0");
        assert_eq!(wrapped.fields[0].type_name.as_deref(), Some("KeySet"));
        assert_eq!(wrapped.fields[1].type_name, None);
    }

    #[test]
    fn module_declarations_carry_their_place_and_whether_only_a_test_declares_them() {
        let text = "mod plain;\n#[cfg(test)]\n#[allow(unused)]\npub(crate) mod tests;\n\
                    #[cfg(test)]\nmod inline {\n    mod helper;\n}\n\
                    mod outer {\n    #[path = \"x.rs\"]\n    mod r#type;\n}\n";
        let decls: Vec<_> = parse(text)
            .mod_decls()
            .iter()
            .map(|d| {
                (
                    d.name.clone(),
                    d.path.clone(),
                    d.inline.clone(),
                    d.test_only,
                )
            })
            .collect();
        assert_eq!(
            decls,
            [
                ("plain".to_string(), None, vec![], false),
                ("tests".to_string(), None, vec![], true),
                ("helper".to_string(), None, vec!["inline".to_string()], true),
                (
                    "type".to_string(),
                    Some("x.rs".to_string()),
                    vec!["outer".to_string()],
                    false
                ),
            ]
        );
    }

    #[test]
    fn an_inline_module_is_named_by_what_holds_it_and_spans_its_attributes() {
        let text = "#[path = \"dir\"]\nmod outer {\n    #[cfg(all(test, not(miri)))]\n    \
                    #[allow(dead_code)]\n    pub(crate) mod tests { fn t() {} }\n    mod away;\n}\n";
        let syntax = parse(text);
        let of = |module: &InlineMod| {
            (
                module.chain.join("::"),
                text[module.span.clone()].lines().next().map(str::to_string),
                module.cfg.clone(),
            )
        };
        let named = |name: &str| Cfg::Named(name.to_string());
        let gate = Cfg::All(vec![Cfg::Test, Cfg::Not(Box::new(named("miri")))]);
        assert_eq!(
            syntax.inline_mods().iter().map(of).collect::<Vec<_>>(),
            [
                (
                    "outer".to_string(),
                    Some("#[path = \"dir\"]".to_string()),
                    Vec::new()
                ),
                (
                    "outer::tests".to_string(),
                    Some("#[cfg(all(test, not(miri)))]".to_string()),
                    vec![gate]
                ),
            ]
        );
        assert!(text[syntax.inline_mods()[1].span.clone()].ends_with("{ fn t() {} }"));
        assert_eq!(syntax.mod_decls()[0].inline, ["dir"]);
        assert_eq!(syntax.mod_decls()[0].chain, ["outer"]);
    }

    #[test]
    fn a_fragment_another_file_includes_is_read_as_statements() {
        let syntax = parse("[\n    (1, \"a\"),\n    (2, \"b\"),\n]\n");
        assert!(syntax.items().is_empty());
        let syntax = parse("let x = 1;\nfn local() {}\nx\n");
        assert_eq!(syntax.items()[0].name, "local");
    }

    #[test]
    fn text_that_is_no_rust_is_refused_with_its_line() {
        let error = Syntax::parse("fn ok() {}\nfn broken( {\n").unwrap_err();
        assert!(error.starts_with("line "), "{error}");
    }

    #[test]
    fn a_shebang_and_a_byte_order_mark_keep_every_offset() {
        let text = "\u{feff}#!/usr/bin/env x\nfn f() {}\n";
        let syntax = parse(text);
        assert_eq!(&text[syntax.items()[0].span.clone()], "fn f() {}");
    }
}
