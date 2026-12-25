// SCE-GENERATED — DO NOT EDIT
// source-hash: 44ddb74264e2c0290e289e42224267d427cdeb274c454b345d9e75e89270f95a
// source: tmp_lower_pdu_kind.scxml
// SCE-MAP: tmp_lower_pdu_kind.scxml:11 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="enum")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x44ddb74264e2c029;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TmpLowerPduKind {
    #[default]
    Hello = 1,
    Command = 3,
    Reset = 6,
    RunProcedure = 7,
}

#[allow(dead_code)]
impl TmpLowerPduKind {
    /// The carrier value this variant declares.
    pub const fn to_underlying(self) -> u8 {
        self as u8
    }

    /// The variant `raw` declares, or `None` — the declared set is closed,
    /// so a value outside it is not a value of this type.
    pub const fn from_underlying(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Hello),
            3 => Some(Self::Command),
            6 => Some(Self::Reset),
            7 => Some(Self::RunProcedure),
            _ => None,
        }
    }

    /// The name the document declares for this variant.
    pub const fn declared_name(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::Command => "command",
            Self::Reset => "reset",
            Self::RunProcedure => "run_procedure",
        }
    }
}

/// docs/adr/0108, D1: a value of this enum is a key of a map by the number its
/// document declares for it.
impl ::sce_forge_runtime::portable::MapKey for TmpLowerPduKind {
    const ATOMS: usize = 1;
    #[inline]
    fn atom(&self, _at: usize) -> ::sce_forge_runtime::portable::KeyAtom<'_> {
        ::sce_forge_runtime::portable::KeyAtom::Integer(::core::convert::From::from(self.to_underlying()))
    }
}