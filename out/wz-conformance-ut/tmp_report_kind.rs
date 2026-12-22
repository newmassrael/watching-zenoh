// SCE-GENERATED — DO NOT EDIT
// source-hash: 271eb73b8949ec2defc8ad00717a35b0a93ffdaf0b180cae4623ef73e7178a64
// source: tmp_report_kind.scxml
// SCE-MAP: tmp_report_kind.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x271eb73b8949ec2d;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpReportKind {
    #[default]
    SAMPLE = 100,
    QUERY = 101,
    REPLY = 102,
    REPLYEND = 103,
}

#[allow(dead_code)]
impl TmpReportKind {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            100 => Some(Self::SAMPLE),
            101 => Some(Self::QUERY),
            102 => Some(Self::REPLY),
            103 => Some(Self::REPLYEND),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::SAMPLE => "SAMPLE",
            Self::QUERY => "QUERY",
            Self::REPLY => "REPLY",
            Self::REPLYEND => "REPLY_END",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpReportKind {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}