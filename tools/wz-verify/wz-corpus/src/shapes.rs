// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What each type and static of a file holds, read by the grammar (`syn`): every field of a
//! struct, of an enum's variant and of a union, every `static`, and every `type` alias, each
//! with the shape of the type it names.
//!
//! A gate that asks where a layer keeps rows of a table reads the shape, not the text: a field's
//! type written over several lines, nested generics and a path through `core::` or `alloc::`
//! read as one tree. The file is parsed apart from [`crate::Syntax`], which keeps no types: only
//! the gates that judge what a type holds ask for this view, once per file
//! ([`crate::SourceFile::shapes`]).
//!
//! What the reader does not see: a field a `macro_rules!` template declares (its body is no
//! item until it is expanded), and a field a build script or a proc macro writes. A macro whose
//! body reads as items (`thread_local!`) is read.

use std::str::FromStr;

use proc_macro2::TokenStream;
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::visit::{self, Visit};
use syn::{Attribute, Fields, GenericArgument, PathArguments, ReturnType, Type};

use crate::cfg;

/// The shape of a type, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A path (`Vec<Row>`, `core::cell::Cell<u8>`, `T`): each segment with the types its
    /// generic arguments name. A lifetime and a const argument are left out.
    Path(Vec<Segment>),
    /// `[elem; len]`.
    Array(Box<Shape>),
    /// `[elem]`.
    Slice(Box<Shape>),
    /// `&elem` (shared) or `&mut elem`.
    Ref {
        mutable: bool,
        elem: Box<Shape>,
    },
    /// `*const elem` or `*mut elem`.
    Ptr(Box<Shape>),
    Tuple(Vec<Shape>),
    /// A function pointer: what it takes and gives is no storage of the value that holds it.
    FnPtr,
    /// `dyn Trait`, `impl Trait`, `!`, `_`, a macro in type position.
    Opaque,
}

/// One segment of a path type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub ident: String,
    /// The types among its generic arguments, in their order (an associated type's binding
    /// `Item = T` gives `T`).
    pub args: Vec<Shape>,
}

impl Shape {
    /// The last segment of a path type.
    pub fn last(&self) -> Option<&Segment> {
        match self {
            Shape::Path(segments) => segments.last(),
            _ => None,
        }
    }
}

/// What kind of item a site is a part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    /// A field of a struct.
    Struct,
    /// A field of an enum's variant.
    Variant,
    /// A field of a union.
    Union,
    /// A `static` item.
    Static,
}

/// A place a value of a type is kept: a field, or a static.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub kind: SiteKind,
    /// The inline modules it is inside, outermost first, by their names.
    pub inline: Vec<String>,
    /// The type the field belongs to (`Engine`, `Engine::Running` for a variant's field); the
    /// static's own name.
    pub item: String,
    /// The field's name, or its position in a tuple; empty for a static.
    pub field: String,
    /// The offset of the field's (or the static's) first token.
    pub at: usize,
    pub shape: Shape,
}

/// A `type` alias outside an `impl` or a trait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    pub name: String,
    pub shape: Shape,
}

/// What the types and statics of a file hold. Nothing that exists only in a test build is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shapes {
    pub sites: Vec<Site>,
    pub aliases: Vec<Alias>,
}

impl Shapes {
    /// `text` read as a file of items, or, failing that, as the statements a file that another
    /// `include!`s holds; the error names the line the grammar stopped at.
    pub fn parse(text: &str) -> Result<Shapes, String> {
        let mut reader = Reader::default();
        let read = match syn::parse_file(text) {
            Ok(file) => {
                if !cfg::requires_test(&file.attrs) {
                    reader.visit_file(&file);
                }
                Ok(())
            }
            Err(file_error) => {
                let stmts = TokenStream::from_str(text)
                    .ok()
                    .and_then(|tokens| syn::Block::parse_within.parse2(tokens).ok());
                match stmts {
                    Some(stmts) => {
                        for stmt in &stmts {
                            reader.visit_stmt(stmt);
                        }
                        Ok(())
                    }
                    None => Err(format!(
                        "line {}: {file_error}",
                        file_error.span().start().line
                    )),
                }
            }
        };
        // Every offset is a byte offset now; the thread's map from spans to the text is let go
        // of, as `Syntax::parse` lets it go.
        proc_macro2::extra::invalidate_current_thread_spans();
        read.map(|()| reader.shapes)
    }
}

/// The shape of `ty`.
pub fn shape_of(ty: &Type) -> Shape {
    match ty {
        Type::Path(path) => {
            let mut segments: Vec<Segment> = Vec::new();
            if let Some(qself) = &path.qself {
                segments.push(Segment {
                    ident: "<qualified>".to_string(),
                    args: vec![shape_of(&qself.ty)],
                });
            }
            segments.extend(path.path.segments.iter().map(|segment| {
                Segment {
                    ident: segment.ident.unraw().to_string(),
                    args: match &segment.arguments {
                        PathArguments::AngleBracketed(angle) => angle
                            .args
                            .iter()
                            .filter_map(|arg| match arg {
                                GenericArgument::Type(ty) => Some(shape_of(ty)),
                                GenericArgument::AssocType(assoc) => Some(shape_of(&assoc.ty)),
                                _ => None,
                            })
                            .collect(),
                        PathArguments::Parenthesized(paren) => {
                            let mut args: Vec<Shape> = paren.inputs.iter().map(shape_of).collect();
                            if let ReturnType::Type(_, ty) = &paren.output {
                                args.push(shape_of(ty));
                            }
                            args
                        }
                        PathArguments::None => Vec::new(),
                    },
                }
            }));
            Shape::Path(segments)
        }
        Type::Array(array) => Shape::Array(Box::new(shape_of(&array.elem))),
        Type::Slice(slice) => Shape::Slice(Box::new(shape_of(&slice.elem))),
        Type::Reference(reference) => Shape::Ref {
            mutable: reference.mutability.is_some(),
            elem: Box::new(shape_of(&reference.elem)),
        },
        Type::Ptr(ptr) => Shape::Ptr(Box::new(shape_of(&ptr.elem))),
        Type::Tuple(tuple) => Shape::Tuple(tuple.elems.iter().map(shape_of).collect()),
        Type::Paren(paren) => shape_of(&paren.elem),
        Type::Group(group) => shape_of(&group.elem),
        Type::BareFn(_) => Shape::FnPtr,
        _ => Shape::Opaque,
    }
}

#[derive(Default)]
struct Reader {
    shapes: Shapes,
    /// The inline modules the visit is inside.
    inline: Vec<String>,
}

impl Reader {
    fn site(&mut self, kind: SiteKind, item: String, field: String, at: usize, ty: &Type) {
        self.shapes.sites.push(Site {
            kind,
            inline: self.inline.clone(),
            item,
            field,
            at,
            shape: shape_of(ty),
        });
    }

    fn fields(&mut self, kind: SiteKind, item: &str, fields: &Fields) {
        let members: Vec<(String, &syn::Field)> = match fields {
            Fields::Named(named) => named
                .named
                .iter()
                .map(|f| {
                    let name = f.ident.as_ref().map(|i| i.unraw().to_string());
                    (name.unwrap_or_default(), f)
                })
                .collect(),
            Fields::Unnamed(unnamed) => unnamed
                .unnamed
                .iter()
                .enumerate()
                .map(|(index, f)| (index.to_string(), f))
                .collect(),
            Fields::Unit => Vec::new(),
        };
        for (name, field) in members {
            if cfg::requires_test(&field.attrs) {
                continue;
            }
            let at = syn::spanned::Spanned::span(field).byte_range().start;
            self.site(kind, item.to_string(), name, at, &field.ty);
        }
    }

    /// A macro's body read as items, so what a `thread_local!` declares is read as the
    /// expansion holds it. A body that is no file of items (a `macro_rules!` template, an
    /// expression) declares nothing this reader can name.
    fn macro_body(&mut self, tokens: &TokenStream) {
        if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
            if !cfg::requires_test(&file.attrs) {
                for item in &file.items {
                    self.visit_item(item);
                }
            }
        }
    }
}

/// The attributes of an item, where it has them.
fn item_attrs(item: &syn::Item) -> &[Attribute] {
    match item {
        syn::Item::Const(i) => &i.attrs,
        syn::Item::Enum(i) => &i.attrs,
        syn::Item::Fn(i) => &i.attrs,
        syn::Item::ForeignMod(i) => &i.attrs,
        syn::Item::Impl(i) => &i.attrs,
        syn::Item::Macro(i) => &i.attrs,
        syn::Item::Mod(i) => &i.attrs,
        syn::Item::Static(i) => &i.attrs,
        syn::Item::Struct(i) => &i.attrs,
        syn::Item::Trait(i) => &i.attrs,
        syn::Item::Type(i) => &i.attrs,
        syn::Item::Union(i) => &i.attrs,
        _ => &[],
    }
}

impl<'ast> Visit<'ast> for Reader {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if cfg::requires_test(item_attrs(item)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let attrs: &[Attribute] = match item {
            syn::ImplItem::Const(i) => &i.attrs,
            syn::ImplItem::Fn(i) => &i.attrs,
            syn::ImplItem::Type(i) => &i.attrs,
            syn::ImplItem::Macro(i) => &i.attrs,
            _ => &[],
        };
        if !cfg::requires_test(attrs) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        let attrs: &[Attribute] = match item {
            syn::TraitItem::Const(i) => &i.attrs,
            syn::TraitItem::Fn(i) => &i.attrs,
            syn::TraitItem::Type(i) => &i.attrs,
            syn::TraitItem::Macro(i) => &i.attrs,
            _ => &[],
        };
        if !cfg::requires_test(attrs) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        let attrs: &[Attribute] = match stmt {
            syn::Stmt::Local(local) => &local.attrs,
            syn::Stmt::Macro(mac) => &mac.attrs,
            _ => &[],
        };
        if !cfg::requires_test(attrs) {
            visit::visit_stmt(self, stmt);
        }
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.content.is_none() {
            return;
        }
        self.inline.push(item.ident.unraw().to_string());
        visit::visit_item_mod(self, item);
        self.inline.pop();
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        self.fields(
            SiteKind::Struct,
            &item.ident.unraw().to_string(),
            &item.fields,
        );
        visit::visit_item_struct(self, item);
    }

    fn visit_item_union(&mut self, item: &'ast syn::ItemUnion) {
        let fields = Fields::Named(item.fields.clone());
        self.fields(SiteKind::Union, &item.ident.unraw().to_string(), &fields);
        visit::visit_item_union(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        let name = item.ident.unraw().to_string();
        for variant in &item.variants {
            if cfg::requires_test(&variant.attrs) {
                continue;
            }
            let item = format!("{name}::{}", variant.ident.unraw());
            self.fields(SiteKind::Variant, &item, &variant.fields);
        }
        visit::visit_item_enum(self, item);
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        let at = item.static_token.span.byte_range().start;
        self.site(
            SiteKind::Static,
            item.ident.unraw().to_string(),
            String::new(),
            at,
            &item.ty,
        );
        visit::visit_item_static(self, item);
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        self.shapes.aliases.push(Alias {
            name: item.ident.unraw().to_string(),
            shape: shape_of(&item.ty),
        });
        visit::visit_item_type(self, item);
    }

    fn visit_item_foreign_mod(&mut self, _item: &'ast syn::ItemForeignMod) {
        // A foreign static is the other side's storage, named here.
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.macro_body(&mac.tokens);
    }
}

#[cfg(test)]
mod tests {
    use super::{Shape, Shapes, SiteKind};

    fn parse(text: &str) -> Shapes {
        Shapes::parse(text).expect("the fixture parses")
    }

    /// Each site as `item.field`, in the order of the text.
    fn names(shapes: &Shapes) -> Vec<String> {
        shapes
            .sites
            .iter()
            .map(|site| {
                format!(
                    "{}{}.{}",
                    site.inline
                        .iter()
                        .map(|m| format!("{m}::"))
                        .collect::<String>(),
                    site.item,
                    site.field
                )
            })
            .collect()
    }

    #[test]
    fn every_field_of_a_struct_a_variant_and_a_union_and_every_static_is_a_site() {
        let shapes = parse(
            "pub struct A<T: B<u8>> where T: Clone {\n    pub rows: Vec<\n        Row,\n    >,\n    n: u8,\n}\n\
             struct P(pub [Slot; 4], u8);\n\
             enum E { Run { held: BTreeMap<u64, Row> }, Wait(Option<u8>), Idle }\n\
             union U { a: u32, b: f32 }\n\
             static mut TABLE: Mutex<Vec<Row>> = Mutex::new(Vec::new());\n\
             mod inner { pub(crate) struct C { c: u8 } }\n",
        );
        assert_eq!(
            names(&shapes),
            [
                "A.rows",
                "A.n",
                "P.0",
                "P.1",
                "E::Run.held",
                "E::Wait.0",
                "U.a",
                "U.b",
                "TABLE.",
                "inner::C.c"
            ]
        );
        let kinds: Vec<SiteKind> = shapes.sites.iter().map(|s| s.kind).collect();
        assert_eq!(kinds[4], SiteKind::Variant);
        assert_eq!(kinds[6], SiteKind::Union);
        assert_eq!(kinds[8], SiteKind::Static);
    }

    #[test]
    fn what_exists_only_in_a_test_build_is_no_site() {
        let shapes = parse(
            "struct A { a: u8, #[cfg(test)] b: Vec<Row> }\n\
             #[cfg(test)]\nmod tests { struct T { t: Vec<Row> } }\n\
             #[cfg(all(test, feature = \"x\"))]\nstatic S: u8 = 0;\n\
             enum E { #[cfg(test)] Probe(Vec<Row>), Live(u8) }\n\
             fn f() { #[cfg(test)] static IN: u8 = 0; static OUT: u8 = 0; }\n",
        );
        assert_eq!(names(&shapes), ["A.a", "E::Live.0", "OUT."]);
        assert_eq!(
            parse("#![cfg(test)]\nstruct A { a: u8 }\n").sites,
            Vec::new()
        );
    }

    #[test]
    fn a_static_a_macro_declares_and_an_alias_are_read() {
        let shapes = parse(
            "thread_local! { static SEEN: RefCell<Vec<Row>> = RefCell::new(Vec::new()); }\n\
             macro_rules! m { ($n:ident) => { struct $n { x: Vec<u8> } }; }\n\
             type Rows = heapless::Vec<Row, 8>;\n",
        );
        assert_eq!(names(&shapes), ["SEEN."]);
        assert_eq!(shapes.aliases.len(), 1);
        assert_eq!(shapes.aliases[0].name, "Rows");
    }

    #[test]
    fn a_shape_keeps_each_segment_and_its_type_arguments() {
        let shapes = parse(
            "struct A<'a> { a: &'a mut [core::cell::Cell<Row>], b: Box<[u8]>, c: *const [T; N], \
             d: fn(u8) -> u8, e: (u8, Vec<Row>), f: &'a dyn Tr }\n",
        );
        let shape = |i: usize| shapes.sites[i].shape.clone();
        let path = |ident: &str, args: Vec<Shape>| {
            Shape::Path(vec![super::Segment {
                ident: ident.to_string(),
                args,
            }])
        };
        assert_eq!(
            shape(0),
            Shape::Ref {
                mutable: true,
                elem: Box::new(Shape::Slice(Box::new(Shape::Path(vec![
                    super::Segment {
                        ident: "core".into(),
                        args: vec![]
                    },
                    super::Segment {
                        ident: "cell".into(),
                        args: vec![]
                    },
                    super::Segment {
                        ident: "Cell".into(),
                        args: vec![path("Row", vec![])]
                    },
                ]))))
            }
        );
        assert_eq!(
            shape(1),
            path("Box", vec![Shape::Slice(Box::new(path("u8", vec![])))])
        );
        assert_eq!(
            shape(2),
            Shape::Ptr(Box::new(Shape::Array(Box::new(path("T", vec![])))))
        );
        assert_eq!(shape(3), Shape::FnPtr);
        assert_eq!(
            shape(4),
            Shape::Tuple(vec![
                path("u8", vec![]),
                path("Vec", vec![path("Row", vec![])])
            ])
        );
        assert_eq!(
            shape(5),
            Shape::Ref {
                mutable: false,
                elem: Box::new(Shape::Opaque)
            }
        );
        assert_eq!(shapes.sites[0].shape.last(), None);
    }
}
