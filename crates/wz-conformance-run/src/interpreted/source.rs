// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One document of the suite, read as XML: its imports, and the attributes of its elements. A name
//! of SCE's namespace and one of none are never both on an element, so an attribute is read by its
//! local name; an attribute no reader knows is refused, since it would change what the document
//! says unseen.

use wz_conformance_suite::documents::{document, imported};

const SCE: &str = "http://sce.dev/ext";

pub(super) type Node<'a> = roxmltree::Node<'a, 'static>;

pub(super) struct Source {
    pub(super) path: String,
    xml: roxmltree::Document<'static>,
}

/// What an import names.
pub(super) struct Import {
    pub(super) kind: String,
    pub(super) path: String,
}

impl Source {
    /// The document at `path`, which must be of the kind `kind`.
    pub(super) fn read(path: &str, kind: &str) -> Result<Self, String> {
        let text = document(path).ok_or_else(|| format!("{path}: is no document of the suite"))?;
        Source::parse(path, text, kind)
    }

    pub(super) fn parse(path: &str, text: &'static str, kind: &str) -> Result<Self, String> {
        let xml =
            roxmltree::Document::parse(text).map_err(|e| format!("{path}: is no XML: {e}"))?;
        let source = Source {
            path: path.to_string(),
            xml,
        };
        match attribute(source.root(), "kind") {
            Some(found) if found == kind => Ok(source),
            found => Err(format!("{path}: is of the kind {found:?}, not {kind}")),
        }
    }

    pub(super) fn root(&self) -> Node<'_> {
        self.xml.root_element()
    }

    pub(super) fn name(&self) -> Result<&str, String> {
        required(self.root(), "name")
    }

    /// The `<data>` of the document's datamodel, or of the document itself.
    pub(super) fn data(&self) -> impl Iterator<Item = Node<'_>> {
        let body = self.body().into_iter();
        body.filter(|node| node.has_tag_name("data"))
    }

    /// The elements of the document's datamodel, or of the document, but its imports.
    pub(super) fn body(&self) -> Vec<Node<'_>> {
        elements(self.root())
            .flat_map(|node| match node.tag_name().name() {
                "datamodel" => elements(node).collect(),
                _ => vec![node],
            })
            .filter(|node| !is(*node, "import"))
            .collect()
    }

    pub(super) fn imports(&self) -> impl Iterator<Item = Node<'_>> {
        elements(self.root()).filter(|node| is(*node, "import"))
    }

    pub(super) fn import_node(&self, alias: &str) -> Result<Node<'_>, String> {
        self.imports()
            .find(|node| attribute(*node, "as") == Some(alias))
            .ok_or_else(|| format!("imports nothing as {alias}"))
    }

    pub(super) fn import(&self, alias: &str) -> Result<Import, String> {
        let node = self.import_node(alias)?;
        let src = required(node, "src")?;
        Ok(Import {
            kind: required(node, "kind")?.to_string(),
            path: imported(&self.path, src)
                .ok_or_else(|| format!("imports {src}, outside the suite"))?,
        })
    }

    /// The document the import `alias` names, which must be of the kind `kind`.
    pub(super) fn imported(&self, alias: &str, kind: &str) -> Result<Source, String> {
        Source::read(&self.import(alias)?.path, kind)
    }

    /// `why`, said of this document.
    pub(super) fn wrong(&self, why: impl std::fmt::Display) -> String {
        format!("{}: {why}", self.path)
    }
}

pub(super) fn elements(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    node.children().filter(Node::is_element)
}

/// Whether `node` is the SCE element `name`.
pub(super) fn is(node: Node<'_>, name: &str) -> bool {
    node.has_tag_name((SCE, name))
}

pub(super) fn attribute<'a>(node: Node<'a>, name: &str) -> Option<&'a str> {
    node.attribute((SCE, name)).or_else(|| node.attribute(name))
}

pub(super) fn required<'a>(node: Node<'a>, name: &str) -> Result<&'a str, String> {
    attribute(node, name).ok_or_else(|| format!("<{}> states no {name}", node.tag_name().name()))
}

/// Refuses an attribute of `node` that is none of `known`.
pub(super) fn only(node: Node<'_>, known: &[&str]) -> Result<(), String> {
    match node.attributes().find(|held| !known.contains(&held.name())) {
        None => Ok(()),
        Some(held) => Err(format!(
            "<{}> states {}, which nothing here reads",
            node.tag_name().name(),
            held.name()
        )),
    }
}

/// A whole number, in decimal or in hex after `0x`.
pub(super) fn number(text: &str) -> Result<u64, String> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse(),
    }
    .map_err(|_| format!("{text:?} is no whole number"))
}

pub(super) fn numbered(node: Node<'_>, name: &str) -> Result<Option<u64>, String> {
    attribute(node, name).map(number).transpose()
}

/// The bound a limit states, alone or after the name it is given (`name=64`).
pub(super) fn bound(node: Node<'_>, name: &str) -> Result<usize, String> {
    let text = required(node, name)?;
    let digits = text.rsplit('=').next().unwrap_or(text);
    usize::try_from(number(digits)?).map_err(|e| e.to_string())
}

/// The octets hex digits write, two each.
pub(super) fn octets(digits: &str) -> Result<Vec<u8>, String> {
    let wrong = || format!("{digits:?} writes no whole octets in hex");
    if !digits.len().is_multiple_of(2) || !digits.is_ascii() {
        return Err(wrong());
    }
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).map_err(|_| wrong()))
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A document of the kind `kind` that stands in `directory`, for what no document of the
    /// suite says.
    pub(crate) fn written(directory: &str, kind: &str, more: &str, body: &str) -> Source {
        let text = format!(
            r#"<scxml xmlns="http://www.w3.org/2005/07/scxml" xmlns:sce="{SCE}"
                      sce:kind="{kind}" name="written" {more}>{body}</scxml>"#
        );
        let path = format!("{directory}/written.scxml");
        Source::parse(&path, Box::leak(text.into_boxed_str()), kind).unwrap()
    }

    fn refused(of: Result<Source, String>) -> String {
        of.err().expect("a document that is not read")
    }

    #[test]
    fn a_document_is_read_where_it_is_and_of_its_kind() {
        let path = "ats/cases/tp_init_1.scxml";
        let source = Source::read(path, "test-case").unwrap();
        assert_eq!(source.name(), Ok("tp_init_1"));
        assert!(refused(Source::read(path, "codec")).contains("not codec"));
        assert!(refused(Source::read("ats/none.scxml", "codec")).contains("no document"));
        assert!(refused(Source::parse("x", "<open", "codec")).contains("no XML"));
    }

    #[test]
    fn an_import_is_found_by_its_alias_from_where_the_document_is() {
        let import = |src: &str| {
            let body = format!(r#"<sce:import kind="codec" src="{src}" as="It"/>"#);
            written("ats/ports", "test-port-type", "", &body)
        };
        let source = import("../../tmp/tmp_lower.scxml");
        let found = source.import("It").unwrap();
        assert_eq!(
            (found.kind.as_str(), found.path.as_str()),
            ("codec", "tmp/tmp_lower.scxml")
        );
        assert!(source
            .import("Other")
            .err()
            .unwrap()
            .contains("nothing as Other"));
        assert!(refused(source.imported("It", "enum")).contains("not enum"));
        let outside = import("../../../x.scxml").import("It").err().unwrap();
        assert!(outside.contains("outside the suite"), "{outside}");
    }

    #[test]
    fn an_attribute_nothing_reads_is_refused() {
        let source = written("ats", "codec", "", r#"<data id="a" sce:type="b"/>"#);
        let [data] = source.body()[..] else {
            panic!("one element");
        };
        assert_eq!(only(data, &["id", "type"]), Ok(()));
        assert!(only(data, &["id"]).unwrap_err().contains("states type"));
        assert_eq!(required(data, "type"), Ok("b"));
        assert!(required(data, "expr").unwrap_err().contains("no expr"));
    }

    #[test]
    fn numbers_and_octets_are_read_as_they_are_written() {
        assert_eq!((number("10"), number("0x1f")), (Ok(10), Ok(31)));
        assert!(number("-1").is_err() && number("0x").is_err() && number("").is_err());
        let source = written(
            "ats",
            "codec",
            "",
            r#"<data most="key_max=256" least="4"/>"#,
        );
        let data = source.body()[0];
        assert_eq!(
            (bound(data, "most"), bound(data, "least")),
            (Ok(256), Ok(4))
        );
        assert_eq!(octets("0aFF"), Ok(vec![0x0a, 0xff]));
        assert_eq!(octets(""), Ok(Vec::new()));
        for wrong in ["0", "0g", "\u{e9}"] {
            assert!(octets(wrong).is_err(), "{wrong}");
        }
    }
}
