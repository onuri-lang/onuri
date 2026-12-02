//! Registers and operand widths.

use std::fmt;

/// A general-purpose register: X0..X30, the zero register or the stack
/// pointer.
///
/// In A64 the register number 31 means either ZR or SP depending on the
/// operand. The two are distinct values here, and each operand position
/// accepts only the one its encoding gives: an operand that reads ZR
/// rejects [`Reg::SP`] and the other way round. The width (W or X view) is a
/// property of the instruction ([`Width`]), not of the register.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reg(u8);

macro_rules! consts {
    ($ty:ident; $($name:ident = $n:expr),* $(,)?) => {
        $(pub const $name: $ty = $ty($n);)*
    };
}

impl Reg {
    consts! {
        Reg;
        X0 = 0, X1 = 1, X2 = 2, X3 = 3, X4 = 4, X5 = 5, X6 = 6, X7 = 7,
        X8 = 8, X9 = 9, X10 = 10, X11 = 11, X12 = 12, X13 = 13, X14 = 14,
        X15 = 15, X16 = 16, X17 = 17, X18 = 18, X19 = 19, X20 = 20,
        X21 = 21, X22 = 22, X23 = 23, X24 = 24, X25 = 25, X26 = 26,
        X27 = 27, X28 = 28, X29 = 29, X30 = 30,
    }
    /// The frame pointer, X29 (AAPCS64).
    pub const FP: Reg = Reg(29);
    /// The link register, X30.
    pub const LR: Reg = Reg(30);
    /// The zero register (XZR or WZR): reads 0, writes are discarded.
    pub const ZR: Reg = Reg(31);
    /// The stack pointer (SP or WSP).
    pub const SP: Reg = Reg(32);

    /// X`n` for `n` in 0..=30.
    pub const fn x(n: u8) -> Option<Reg> {
        if n <= 30 { Some(Reg(n)) } else { None }
    }

    /// The 5-bit field value: 0..=30, or 31 for both ZR and SP.
    pub const fn field(self) -> u32 {
        if self.0 == 32 { 31 } else { self.0 as u32 }
    }

    pub const fn is_sp(self) -> bool {
        self.0 == 32
    }

    pub const fn is_zr(self) -> bool {
        self.0 == 31
    }
}

impl fmt::Debug for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            31 => f.write_str("zr"),
            32 => f.write_str("sp"),
            n => write!(f, "x{n}"),
        }
    }
}

/// A SIMD and floating-point register V0..V31, used here as a scalar S
/// (32-bit) or D (64-bit) register; the view is given by [`FpSize`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VReg(u8);

impl VReg {
    consts! {
        VReg;
        V0 = 0, V1 = 1, V2 = 2, V3 = 3, V4 = 4, V5 = 5, V6 = 6, V7 = 7,
        V8 = 8, V9 = 9, V10 = 10, V11 = 11, V12 = 12, V13 = 13, V14 = 14,
        V15 = 15, V16 = 16, V17 = 17, V18 = 18, V19 = 19, V20 = 20,
        V21 = 21, V22 = 22, V23 = 23, V24 = 24, V25 = 25, V26 = 26,
        V27 = 27, V28 = 28, V29 = 29, V30 = 30, V31 = 31,
    }

    /// V`n` for `n` in 0..=31.
    pub const fn new(n: u8) -> Option<VReg> {
        if n <= 31 { Some(VReg(n)) } else { None }
    }

    /// The 5-bit field value.
    pub const fn field(self) -> u32 {
        self.0 as u32
    }
}

impl fmt::Debug for VReg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

/// Operand width of an integer instruction: the `sf` bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    /// 32-bit (W registers). Results are zero-extended into the X register.
    W,
    /// 64-bit (X registers).
    X,
}

impl Width {
    pub const fn bits(self) -> u32 {
        match self {
            Width::W => 32,
            Width::X => 64,
        }
    }

    /// The `sf` field.
    pub const fn sf(self) -> u32 {
        match self {
            Width::W => 0,
            Width::X => 1,
        }
    }
}

/// Scalar floating-point precision: the `ftype` field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FpSize {
    /// Single precision (S registers, `f32`).
    S,
    /// Double precision (D registers, `f64`).
    D,
}

impl FpSize {
    /// The `ftype` field (00 single, 01 double).
    pub const fn ftype(self) -> u32 {
        match self {
            FpSize::S => 0,
            FpSize::D => 1,
        }
    }

    pub const fn bytes(self) -> u32 {
        match self {
            FpSize::S => 4,
            FpSize::D => 8,
        }
    }
}
