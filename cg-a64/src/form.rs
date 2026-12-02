//! The list of encoding forms the encoder emits.
//!
//! A form is one decode class of the Arm ARM (C4.1): every word the encoder
//! produces belongs to exactly one form, and the form's fixed bits are given
//! by [`Form::pattern`]. A decoder (the `a64-sim` simulator) can use
//! [`Form::ALL`] and the patterns to check that it classifies every emitted
//! word the same way.

/// An A64 encoding form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Form {
    /// Add/subtract (immediate): ADD, ADDS, SUB, SUBS.
    AddSubImm,
    /// Add/subtract (shifted register).
    AddSubShifted,
    /// Add/subtract (extended register).
    AddSubExtended,
    /// Add/subtract (with carry): ADC, ADCS, SBC, SBCS.
    AddSubCarry,
    /// Logical (immediate): AND, ORR, EOR, ANDS.
    LogicalImm,
    /// Logical (shifted register): AND, BIC, ORR, ORN, EOR, EON, ANDS, BICS.
    LogicalShifted,
    /// Move wide (immediate): MOVN, MOVZ, MOVK.
    MoveWide,
    /// Bitfield: SBFM, BFM, UBFM.
    Bitfield,
    /// Extract: EXTR.
    Extract,
    /// Data-processing (1 source): RBIT, REV16, REV32, REV, CLZ, CLS.
    DataProc1,
    /// Data-processing (2 source): UDIV, SDIV, LSLV, LSRV, ASRV, RORV.
    DataProc2,
    /// Data-processing (3 source): MADD, MSUB, SMADDL, SMSUBL, SMULH,
    /// UMADDL, UMSUBL, UMULH.
    DataProc3,
    /// Conditional select: CSEL, CSINC, CSINV, CSNEG.
    CondSelect,
    /// Conditional compare (register): CCMN, CCMP.
    CondCompareReg,
    /// Conditional compare (immediate): CCMN, CCMP.
    CondCompareImm,
    /// PC-relative address: ADR.
    Adr,
    /// PC-relative page address: ADRP.
    Adrp,
    /// Load/store register (unsigned immediate), integer and FP.
    LdstUimm,
    /// Load/store register (unscaled immediate): LDUR, STUR and kin.
    LdstUnscaled,
    /// Load/store register (immediate pre-indexed).
    LdstPreIndex,
    /// Load/store register (immediate post-indexed).
    LdstPostIndex,
    /// Load/store register (register offset).
    LdstRegOffset,
    /// Load register (literal), integer and FP.
    LdrLiteral,
    /// Load/store register pair (signed offset), integer and FP.
    LdstPairOffset,
    /// Load/store register pair (pre-indexed).
    LdstPairPreIndex,
    /// Load/store register pair (post-indexed).
    LdstPairPostIndex,
    /// Load/store exclusive register: LDXR, LDAXR, STXR, STLXR.
    LdstExclusive,
    /// Load-acquire/store-release register: LDAR, STLR.
    LdstOrdered,
    /// Compare and swap: CAS, CASA, CASL, CASAL.
    Cas,
    /// Atomic memory operations: LDADD, LDCLR, LDEOR, LDSET, SWP.
    AtomicRmw,
    /// Unconditional branch (immediate): B.
    B,
    /// Branch with link (immediate): BL.
    Bl,
    /// Conditional branch: B.cond.
    BCond,
    /// Compare and branch: CBZ, CBNZ.
    Cbz,
    /// Test and branch: TBZ, TBNZ.
    Tbz,
    /// Branch to register: BR.
    Br,
    /// Branch with link to register: BLR.
    Blr,
    /// Return: RET.
    Ret,
    /// Supervisor call: SVC.
    Svc,
    /// Breakpoint: BRK.
    Brk,
    /// Permanently undefined: UDF (SIGILL on Linux).
    Udf,
    /// Hint: NOP.
    Nop,
    /// Barriers: DSB, DMB, ISB.
    Barrier,
    /// Move from system register: MRS.
    Mrs,
    /// Move to system register: MSR (register).
    Msr,
    /// Floating-point data-processing (1 source): FMOV, FABS, FNEG,
    /// FSQRT, FCVT.
    FpDataProc1,
    /// Floating-point data-processing (2 source).
    FpDataProc2,
    /// Floating-point compare: FCMP.
    FpCompare,
    /// Floating-point conditional select: FCSEL.
    FpCondSelect,
    /// Conversion between floating-point and integer: SCVTF, UCVTF,
    /// FCVTZS, FCVTZU, FMOV (general).
    FpIntConvert,
}

impl Form {
    /// Every form, in declaration order.
    pub const ALL: [Form; 50] = [
        Form::AddSubImm,
        Form::AddSubShifted,
        Form::AddSubExtended,
        Form::AddSubCarry,
        Form::LogicalImm,
        Form::LogicalShifted,
        Form::MoveWide,
        Form::Bitfield,
        Form::Extract,
        Form::DataProc1,
        Form::DataProc2,
        Form::DataProc3,
        Form::CondSelect,
        Form::CondCompareReg,
        Form::CondCompareImm,
        Form::Adr,
        Form::Adrp,
        Form::LdstUimm,
        Form::LdstUnscaled,
        Form::LdstPreIndex,
        Form::LdstPostIndex,
        Form::LdstRegOffset,
        Form::LdrLiteral,
        Form::LdstPairOffset,
        Form::LdstPairPreIndex,
        Form::LdstPairPostIndex,
        Form::LdstExclusive,
        Form::LdstOrdered,
        Form::Cas,
        Form::AtomicRmw,
        Form::B,
        Form::Bl,
        Form::BCond,
        Form::Cbz,
        Form::Tbz,
        Form::Br,
        Form::Blr,
        Form::Ret,
        Form::Svc,
        Form::Brk,
        Form::Udf,
        Form::Nop,
        Form::Barrier,
        Form::Mrs,
        Form::Msr,
        Form::FpDataProc1,
        Form::FpDataProc2,
        Form::FpCompare,
        Form::FpCondSelect,
        Form::FpIntConvert,
    ];

    /// `(mask, value)`: every word of this form satisfies
    /// `word & mask == value`, and no word of another form does.
    pub const fn pattern(self) -> (u32, u32) {
        match self {
            Form::AddSubImm => (0x1f80_0000, 0x1100_0000),
            Form::AddSubShifted => (0x1f20_0000, 0x0b00_0000),
            Form::AddSubExtended => (0x1f20_0000, 0x0b20_0000),
            Form::AddSubCarry => (0x1fe0_fc00, 0x1a00_0000),
            Form::LogicalImm => (0x1f80_0000, 0x1200_0000),
            Form::LogicalShifted => (0x1f00_0000, 0x0a00_0000),
            Form::MoveWide => (0x1f80_0000, 0x1280_0000),
            Form::Bitfield => (0x1f80_0000, 0x1300_0000),
            Form::Extract => (0x7f80_0000, 0x1380_0000),
            Form::DataProc1 => (0x7fff_0000, 0x5ac0_0000),
            Form::DataProc2 => (0x7fe0_0000, 0x1ac0_0000),
            Form::DataProc3 => (0x7f00_0000, 0x1b00_0000),
            Form::CondSelect => (0x3fe0_0800, 0x1a80_0000),
            Form::CondCompareReg => (0x3fe0_0c10, 0x3a40_0000),
            Form::CondCompareImm => (0x3fe0_0c10, 0x3a40_0800),
            Form::Adr => (0x9f00_0000, 0x1000_0000),
            Form::Adrp => (0x9f00_0000, 0x9000_0000),
            Form::LdstUimm => (0x3b00_0000, 0x3900_0000),
            Form::LdstUnscaled => (0x3b20_0c00, 0x3800_0000),
            Form::LdstPostIndex => (0x3b20_0c00, 0x3800_0400),
            Form::LdstPreIndex => (0x3b20_0c00, 0x3800_0c00),
            Form::LdstRegOffset => (0x3b20_0c00, 0x3820_0800),
            Form::LdrLiteral => (0x3b00_0000, 0x1800_0000),
            Form::LdstPairPostIndex => (0x3b80_0000, 0x2880_0000),
            Form::LdstPairOffset => (0x3b80_0000, 0x2900_0000),
            Form::LdstPairPreIndex => (0x3b80_0000, 0x2980_0000),
            Form::LdstExclusive => (0x3fa0_0000, 0x0800_0000),
            Form::LdstOrdered => (0x3fa0_0000, 0x0880_0000),
            Form::Cas => (0x3fa0_7c00, 0x08a0_7c00),
            Form::AtomicRmw => (0x3f20_0c00, 0x3820_0000),
            Form::B => (0xfc00_0000, 0x1400_0000),
            Form::Bl => (0xfc00_0000, 0x9400_0000),
            Form::BCond => (0xff00_0010, 0x5400_0000),
            Form::Cbz => (0x7e00_0000, 0x3400_0000),
            Form::Tbz => (0x7e00_0000, 0x3600_0000),
            Form::Br => (0xffff_fc1f, 0xd61f_0000),
            Form::Blr => (0xffff_fc1f, 0xd63f_0000),
            Form::Ret => (0xffff_fc1f, 0xd65f_0000),
            Form::Svc => (0xffe0_001f, 0xd400_0001),
            Form::Brk => (0xffe0_001f, 0xd420_0000),
            Form::Udf => (0xffff_0000, 0x0000_0000),
            Form::Nop => (0xffff_ffff, 0xd503_201f),
            Form::Barrier => (0xffff_f09f, 0xd503_309f),
            Form::Mrs => (0xfff0_0000, 0xd530_0000),
            Form::Msr => (0xfff0_0000, 0xd510_0000),
            Form::FpDataProc1 => (0xff20_7c00, 0x1e20_4000),
            Form::FpDataProc2 => (0xff20_0c00, 0x1e20_0800),
            Form::FpCompare => (0xff20_fc07, 0x1e20_2000),
            Form::FpCondSelect => (0xff20_0c00, 0x1e20_0c00),
            Form::FpIntConvert => (0x7f20_fc00, 0x1e20_0000),
        }
    }

    /// Whether `word` has this form's fixed bits.
    pub const fn matches(self, word: u32) -> bool {
        let (mask, value) = self.pattern();
        word & mask == value
    }

    /// The Arm ARM name of the encoding class.
    pub const fn name(self) -> &'static str {
        match self {
            Form::AddSubImm => "add/subtract (immediate)",
            Form::AddSubShifted => "add/subtract (shifted register)",
            Form::AddSubExtended => "add/subtract (extended register)",
            Form::AddSubCarry => "add/subtract (with carry)",
            Form::LogicalImm => "logical (immediate)",
            Form::LogicalShifted => "logical (shifted register)",
            Form::MoveWide => "move wide (immediate)",
            Form::Bitfield => "bitfield",
            Form::Extract => "extract",
            Form::DataProc1 => "data-processing (1 source)",
            Form::DataProc2 => "data-processing (2 source)",
            Form::DataProc3 => "data-processing (3 source)",
            Form::CondSelect => "conditional select",
            Form::CondCompareReg => "conditional compare (register)",
            Form::CondCompareImm => "conditional compare (immediate)",
            Form::Adr => "ADR",
            Form::Adrp => "ADRP",
            Form::LdstUimm => "load/store register (unsigned immediate)",
            Form::LdstUnscaled => "load/store register (unscaled immediate)",
            Form::LdstPreIndex => "load/store register (immediate pre-indexed)",
            Form::LdstPostIndex => "load/store register (immediate post-indexed)",
            Form::LdstRegOffset => "load/store register (register offset)",
            Form::LdrLiteral => "load register (literal)",
            Form::LdstPairOffset => "load/store register pair (offset)",
            Form::LdstPairPreIndex => "load/store register pair (pre-indexed)",
            Form::LdstPairPostIndex => "load/store register pair (post-indexed)",
            Form::LdstExclusive => "load/store exclusive register",
            Form::LdstOrdered => "load-acquire/store-release register",
            Form::Cas => "compare and swap",
            Form::AtomicRmw => "atomic memory operation",
            Form::B => "B",
            Form::Bl => "BL",
            Form::BCond => "B.cond",
            Form::Cbz => "compare and branch",
            Form::Tbz => "test and branch",
            Form::Br => "BR",
            Form::Blr => "BLR",
            Form::Ret => "RET",
            Form::Svc => "SVC",
            Form::Brk => "BRK",
            Form::Udf => "UDF",
            Form::Nop => "NOP",
            Form::Barrier => "barrier",
            Form::Mrs => "MRS",
            Form::Msr => "MSR (register)",
            Form::FpDataProc1 => "floating-point data-processing (1 source)",
            Form::FpDataProc2 => "floating-point data-processing (2 source)",
            Form::FpCompare => "floating-point compare",
            Form::FpCondSelect => "floating-point conditional select",
            Form::FpIntConvert => "conversion between floating-point and integer",
        }
    }
}
