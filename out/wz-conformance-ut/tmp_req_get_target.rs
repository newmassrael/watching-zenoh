// SCE-GENERATED — DO NOT EDIT
// source-hash: f3f353e9df52f519119a400646ab95762dba4c5c52328836e49407e45dcc5a88
// source: tmp_req_get_target.scxml
// SCE-MAP: tmp_req_get_target.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0xf3f353e9df52f519;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpReqGetTarget {
    #[default]
    BestMatching = 0,
    AllMatching = 1,
    AllComplete = 2,
}

#[allow(dead_code)]
impl TmpReqGetTarget {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::BestMatching),
            1 => Some(Self::AllMatching),
            2 => Some(Self::AllComplete),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::BestMatching => "best_matching",
            Self::AllMatching => "all_matching",
            Self::AllComplete => "all_complete",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpReqGetTarget {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}