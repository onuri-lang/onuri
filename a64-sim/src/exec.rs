//! Decode and execute one A64 instruction (Arm ARM DDI 0487, section C4
//! "A64 Instruction Set Encoding"). Every encoding not listed in the crate
//! docs is rejected with [`Trap::Unsupported`]; constrained-unpredictable
//! forms the compiler must never emit (writeback onto the base, `LDP` into
//! one register twice, an exclusive store whose status register overlaps)
//! are rejected with [`Trap::Unpredictable`].

use crate::Machine;

/// Why an instruction did not complete. `step` turns it into a [`crate::Stop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trap {
    Unsupported,
    Unpredictable,
    /// Unmapped address or missing permission (SIGSEGV).
    Segv(u64),
    /// Alignment fault (SIGBUS).
    Bus(u64),
    /// `UDF` (SIGILL).
    Ill,
    Brk(u16),
    Exit(i32),
    Syscall {
        nr: u64,
        why: &'static str,
    },
}

type R<T = ()> = Result<T, Trap>;

/// Bits `hi..=lo` of `w`.
#[inline]
fn bits(w: u32, hi: u32, lo: u32) -> u32 {
    (w >> lo) & ((1u32 << (hi - lo + 1)) - 1)
}

#[inline]
fn bit(w: u32, n: u32) -> bool {
    (w >> n) & 1 == 1
}

/// Sign-extends the low `n` bits of `v`.
#[inline]
fn sext(v: u64, n: u32) -> u64 {
    (((v << (64 - n)) as i64) >> (64 - n)) as u64
}

/// The all-ones value of `n` bits (`n` in 0..=64).
#[inline]
fn ones(n: u32) -> u64 {
    if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }
}

/// Rotates the low `size` bits of `v` right by `r` (`r < size`).
fn ror(v: u64, r: u32, size: u32) -> u64 {
    let v = v & ones(size);
    if r == 0 {
        v
    } else {
        ((v >> r) | (v << (size - r))) & ones(size)
    }
}

/// DecodeBitMasks (Arm ARM, shared pseudocode): `(wmask, tmask)` for a
/// logical immediate (`immediate`) or a bitfield move, or `None` for a
/// reserved encoding.
pub(crate) fn decode_bit_masks(
    n: u32,
    imms: u32,
    immr: u32,
    immediate: bool,
    m: u32,
) -> Option<(u64, u64)> {
    let combined = (n << 6) | (!imms & 0x3F);
    if combined == 0 {
        return None;
    }
    let len = 31 - combined.leading_zeros();
    if len < 1 {
        return None;
    }
    let esize = 1u32 << len;
    if esize > m {
        return None;
    }
    let levels = esize - 1;
    if immediate && imms & levels == levels {
        return None;
    }
    let s = imms & levels;
    let r = immr & levels;
    let d = s.wrapping_sub(r) & levels;
    let welem = ror(ones(s + 1), r, esize);
    let telem = ones(d + 1);
    let mut wmask = 0;
    let mut tmask = 0;
    let mut i = 0;
    while i < m {
        wmask |= welem << i;
        tmask |= telem << i;
        i += esize;
    }
    Some((wmask, tmask))
}

/// LSL/LSR/ASR/ROR of the low `size` bits by `amt` (< size).
fn shift(v: u64, kind: u32, amt: u32, size: u32) -> u64 {
    let v = v & ones(size);
    let r = match kind {
        0 => v << amt,
        1 => v >> amt,
        2 => ((sext(v, size) as i64) >> amt) as u64,
        _ => ror(v, amt, size),
    };
    r & ones(size)
}

/// ExtendReg: UXTB, UXTH, UXTW, UXTX, SXTB, SXTH, SXTW, SXTX, then LSL.
fn extend(v: u64, option: u32, lsl: u32) -> u64 {
    let e = match option {
        0 => v & 0xFF,
        1 => v & 0xFFFF,
        2 => v & 0xFFFF_FFFF,
        3 => v,
        4 => sext(v, 8),
        5 => sext(v, 16),
        6 => sext(v, 32),
        _ => v,
    };
    e << lsl
}

/// AddWithCarry on `size` bits: the result and NZCV, computed on exact
/// 128-bit sums as the Arm ARM pseudocode defines them.
pub(crate) fn add_with_carry(x: u64, y: u64, carry: bool, size: u32) -> (u64, [bool; 4]) {
    let mask = ones(size);
    let (x, y) = (x & mask, y & mask);
    let usum = x as u128 + y as u128 + carry as u128;
    let ssum = sext(x, size) as i64 as i128 + sext(y, size) as i64 as i128 + carry as i128;
    let r = (usum as u64) & mask;
    let n = (r >> (size - 1)) & 1 == 1;
    let z = r == 0;
    let c = r as u128 != usum;
    let v = sext(r, size) as i64 as i128 != ssum;
    (r, [n, z, c, v])
}

impl Machine {
    /// X/W register `r`, 31 = zero register.
    #[inline]
    fn rx(&self, r: u32, sf: bool) -> u64 {
        let v = if r == 31 { 0 } else { self.x[r as usize] };
        if sf { v } else { v & 0xFFFF_FFFF }
    }

    /// Register `r`, 31 = SP.
    #[inline]
    fn rsp(&self, r: u32, sf: bool) -> u64 {
        let v = if r == 31 { self.sp } else { self.x[r as usize] };
        if sf { v } else { v & 0xFFFF_FFFF }
    }

    /// Writes register `r` (31 = zero register: discarded). A W write
    /// zeroes the upper half.
    #[inline]
    fn wx(&mut self, r: u32, sf: bool, v: u64) {
        if r != 31 {
            self.x[r as usize] = if sf { v } else { v & 0xFFFF_FFFF };
        }
    }

    /// Writes register `r`, 31 = SP.
    #[inline]
    fn wsp(&mut self, r: u32, sf: bool, v: u64) {
        let v = if sf { v } else { v & 0xFFFF_FFFF };
        if r == 31 {
            self.sp = v;
        } else {
            self.x[r as usize] = v;
        }
    }

    fn set_nzcv(&mut self, f: [bool; 4]) {
        [self.n, self.z, self.c, self.v] = f;
    }

    /// N and Z of a logical result, C and V cleared.
    fn set_nz(&mut self, r: u64, size: u32) {
        self.set_nzcv([
            (r >> (size - 1)) & 1 == 1,
            r & ones(size) == 0,
            false,
            false,
        ]);
    }

    /// ConditionHolds.
    pub(crate) fn cond(&self, c: u32) -> bool {
        let r = match c >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => true,
        };
        if c & 1 == 1 && c != 15 { !r } else { r }
    }

    /// The base address of a load or store; SP as base must be 16-byte
    /// aligned (Linux sets SCTLR_EL1.SA0), else SIGBUS.
    fn base(&self, rn: u32) -> R<u64> {
        if rn == 31 && !self.sp.is_multiple_of(16) {
            return Err(Trap::Bus(self.sp));
        }
        Ok(self.rsp(rn, true))
    }

    pub(crate) fn load(&mut self, addr: u64, size: u32) -> R<u64> {
        let mut b = [0u8; 8];
        self.mem
            .read(addr, &mut b[..size as usize], crate::mem::PROT_READ)
            .map_err(Trap::Segv)?;
        Ok(u64::from_le_bytes(b))
    }

    pub(crate) fn store(&mut self, addr: u64, size: u32, v: u64) -> R {
        self.mem
            .write(addr, &v.to_le_bytes()[..size as usize], false)
            .map_err(Trap::Segv)
    }

    /// Stores two `size`-byte values back to back as one access, so a
    /// fault on the second half writes nothing.
    fn store_pair(&mut self, addr: u64, size: u32, a: u64, b: u64) -> R {
        let n = size as usize;
        let mut buf = [0u8; 16];
        buf[..n].copy_from_slice(&a.to_le_bytes()[..n]);
        buf[n..2 * n].copy_from_slice(&b.to_le_bytes()[..n]);
        self.mem
            .write(addr, &buf[..2 * n], false)
            .map_err(Trap::Segv)
    }

    fn aligned(addr: u64, size: u64) -> R {
        if !addr.is_multiple_of(size) {
            Err(Trap::Bus(addr))
        } else {
            Ok(())
        }
    }

    /// Executes `w`, fetched from `pc`. `self.pc` is already `pc + 4`;
    /// branches overwrite it.
    pub(crate) fn exec(&mut self, w: u32, pc: u64) -> R {
        if w >> 16 == 0 {
            return Err(Trap::Ill); // UDF #imm16
        }
        match bits(w, 28, 25) {
            0b1000 | 0b1001 => self.dp_imm(w, pc),
            0b1010 | 0b1011 => self.branch_sys(w, pc),
            0b0100 | 0b0110 | 0b1100 | 0b1110 => self.ldst(w, pc),
            0b0101 | 0b1101 => self.dp_reg(w),
            0b0111 | 0b1111 => self.fp(w),
            _ => Err(Trap::Unsupported),
        }
    }

    fn dp_imm(&mut self, w: u32, pc: u64) -> R {
        let sf = bit(w, 31);
        let size = if sf { 64 } else { 32 };
        let rd = bits(w, 4, 0);
        let rn = bits(w, 9, 5);
        match bits(w, 28, 23) {
            // ADR, ADRP
            0b100000 | 0b100001 => {
                let imm = sext(((bits(w, 23, 5) << 2) | bits(w, 30, 29)) as u64, 21);
                let v = if sf {
                    (pc & !0xFFF).wrapping_add(imm << 12)
                } else {
                    pc.wrapping_add(imm)
                };
                self.wx(rd, true, v);
            }
            // ADD, ADDS, SUB, SUBS (immediate)
            0b100010 => {
                let sub = bit(w, 30);
                let s = bit(w, 29);
                let imm = (bits(w, 21, 10) as u64) << if bit(w, 22) { 12 } else { 0 };
                let y = if sub { !imm } else { imm };
                let (r, f) = add_with_carry(self.rsp(rn, sf), y, sub, size);
                if s {
                    self.set_nzcv(f);
                    self.wx(rd, sf, r);
                } else {
                    self.wsp(rd, sf, r);
                }
            }
            // AND, ORR, EOR, ANDS (immediate)
            0b100100 => {
                let n = bits(w, 22, 22);
                if !sf && n == 1 {
                    return Err(Trap::Unsupported);
                }
                let (imm, _) = decode_bit_masks(n, bits(w, 15, 10), bits(w, 21, 16), true, size)
                    .ok_or(Trap::Unsupported)?;
                let a = self.rx(rn, sf);
                match bits(w, 30, 29) {
                    0 => self.wsp(rd, sf, a & imm),
                    1 => self.wsp(rd, sf, a | imm),
                    2 => self.wsp(rd, sf, a ^ imm),
                    _ => {
                        self.set_nz(a & imm, size);
                        self.wx(rd, sf, a & imm);
                    }
                }
            }
            // MOVN, MOVZ, MOVK
            0b100101 => {
                let opc = bits(w, 30, 29);
                let hw = bits(w, 22, 21);
                if opc == 1 || (!sf && hw >= 2) {
                    return Err(Trap::Unsupported);
                }
                let pos = hw * 16;
                let imm = (bits(w, 20, 5) as u64) << pos;
                let v = match opc {
                    0 => !imm,
                    2 => imm,
                    _ => (self.rx(rd, true) & !(0xFFFFu64 << pos)) | imm,
                };
                self.wx(rd, sf, v);
            }
            // SBFM, BFM, UBFM
            0b100110 => {
                let opc = bits(w, 30, 29);
                let n = bits(w, 22, 22);
                let immr = bits(w, 21, 16);
                let imms = bits(w, 15, 10);
                if opc == 3 || (n == 1) != sf || (!sf && (immr | imms) & 0x20 != 0) {
                    return Err(Trap::Unsupported);
                }
                let (wmask, tmask) =
                    decode_bit_masks(n, imms, immr, false, size).ok_or(Trap::Unsupported)?;
                let src = self.rx(rn, sf);
                let dst = if opc == 1 { self.rx(rd, sf) } else { 0 };
                let bot = (dst & !wmask) | (ror(src, immr, size) & wmask);
                let top = if opc == 0 {
                    if (src >> imms) & 1 == 1 { u64::MAX } else { 0 }
                } else {
                    dst
                };
                self.wx(rd, sf, ((top & !tmask) | (bot & tmask)) & ones(size));
            }
            // EXTR
            0b100111 => {
                let imms = bits(w, 15, 10);
                if bits(w, 30, 29) != 0 || bit(w, 21) || bit(w, 22) != sf || (!sf && imms >= 32) {
                    return Err(Trap::Unsupported);
                }
                let rm = bits(w, 20, 16);
                let cat = ((self.rx(rn, sf) as u128) << size) | self.rx(rm, sf) as u128;
                self.wx(rd, sf, (cat >> imms) as u64 & ones(size));
            }
            _ => return Err(Trap::Unsupported),
        }
        Ok(())
    }

    fn branch_sys(&mut self, w: u32, pc: u64) -> R {
        if bits(w, 30, 26) == 0b00101 {
            // B, BL
            if bit(w, 31) {
                self.x[30] = pc.wrapping_add(4);
            }
            self.pc = pc.wrapping_add(sext((bits(w, 25, 0) as u64) << 2, 28));
        } else if bits(w, 31, 24) == 0b0101_0100 {
            // B.cond (bit 4 set is BC.cond, FEAT_HBC: not supported)
            if bit(w, 4) {
                return Err(Trap::Unsupported);
            }
            if self.cond(bits(w, 3, 0)) {
                self.pc = pc.wrapping_add(sext((bits(w, 23, 5) as u64) << 2, 21));
            }
        } else if bits(w, 30, 25) == 0b011010 {
            // CBZ, CBNZ
            let zero = self.rx(bits(w, 4, 0), bit(w, 31)) == 0;
            if zero != bit(w, 24) {
                self.pc = pc.wrapping_add(sext((bits(w, 23, 5) as u64) << 2, 21));
            }
        } else if bits(w, 30, 25) == 0b011011 {
            // TBZ, TBNZ
            let pos = (bits(w, 31, 31) << 5) | bits(w, 23, 19);
            let set = (self.rx(bits(w, 4, 0), true) >> pos) & 1 == 1;
            if set == bit(w, 24) {
                self.pc = pc.wrapping_add(sext((bits(w, 18, 5) as u64) << 2, 16));
            }
        } else if bits(w, 31, 24) == 0b1101_0100 {
            // Exception generation
            match (bits(w, 23, 21), bits(w, 4, 0)) {
                (0b000, 0b00001) => return self.syscall(),
                (0b001, 0b00000) => return Err(Trap::Brk(bits(w, 20, 5) as u16)),
                _ => return Err(Trap::Unsupported),
            }
        } else if bits(w, 31, 22) == 0b11_0101_0100 {
            return self.system(w);
        } else if bits(w, 31, 25) == 0b110_1011 {
            // BR, BLR, RET
            if bits(w, 20, 16) != 31 || bits(w, 15, 10) != 0 || bits(w, 4, 0) != 0 {
                return Err(Trap::Unsupported);
            }
            let target = self.rx(bits(w, 9, 5), true);
            match bits(w, 24, 21) {
                0 | 2 => {}
                1 => self.x[30] = pc.wrapping_add(4),
                _ => return Err(Trap::Unsupported),
            }
            self.pc = target;
        } else {
            return Err(Trap::Unsupported);
        }
        Ok(())
    }

    fn system(&mut self, w: u32) -> R {
        let l = bit(w, 21);
        let op0 = bits(w, 20, 19);
        let op1 = bits(w, 18, 16);
        let crn = bits(w, 15, 12);
        let crm = bits(w, 11, 8);
        let op2 = bits(w, 7, 5);
        let rt = bits(w, 4, 0);
        if !l && op0 == 0 && op1 == 3 && rt == 31 {
            match (crn, op2) {
                // Hints (NOP, YIELD, BTI, PACIASP, ...): no architectural
                // effect in this model.
                (2, _) => return Ok(()),
                // CLREX
                (3, 2) => {
                    self.monitor = None;
                    return Ok(());
                }
                // DSB, DMB, ISB, SB: one core, in order.
                (3, 4..=7) => return Ok(()),
                _ => return Err(Trap::Unsupported),
            }
        }
        if op0 < 2 {
            return Err(Trap::Unsupported);
        }
        let nzcv = (op0, op1, crn, crm, op2) == (3, 3, 4, 2, 0);
        match (op0, op1, crn, crm, op2, l) {
            (3, 3, 13, 0, 2, _) => {
                // TPIDR_EL0
                if l {
                    self.wx(rt, true, self.tpidr);
                } else {
                    self.tpidr = self.rx(rt, true);
                }
            }
            (3, 3, 4, 4, 0, _) => {
                // FPCR: FP runs only with the Linux reset value (round to
                // nearest, no flush to zero, no default NaN, no traps), so
                // writing any other mode or trap-enable bit stops.
                if l {
                    self.wx(rt, true, self.fpcr);
                } else {
                    let v = self.rx(rt, true);
                    if v != 0 {
                        return Err(Trap::Unsupported);
                    }
                    self.fpcr = v;
                }
            }
            // TPIDRRO_EL0 reads as 0 on Linux user mode.
            (3, 3, 13, 0, 3, true) => self.wx(rt, true, 0),
            // CNTFRQ_EL0, CNTVCT_EL0: one tick per instruction.
            (3, 3, 14, 0, 0, true) => self.wx(rt, true, crate::CNTFRQ),
            (3, 3, 14, 0, 2, true) => self.wx(rt, true, self.steps),
            _ if nzcv => {
                if l {
                    let v = (self.n as u64) << 31
                        | (self.z as u64) << 30
                        | (self.c as u64) << 29
                        | (self.v as u64) << 28;
                    self.wx(rt, true, v);
                } else {
                    let v = self.rx(rt, true);
                    self.set_nzcv([
                        bit(v as u32, 31),
                        bit(v as u32, 30),
                        bit(v as u32, 29),
                        bit(v as u32, 28),
                    ]);
                }
            }
            _ => return Err(Trap::Unsupported),
        }
        Ok(())
    }

    fn ldst(&mut self, w: u32, pc: u64) -> R {
        if bit(w, 26) {
            return Err(Trap::Unsupported); // SIMD and floating point
        }
        if bits(w, 29, 24) == 0b001000 {
            return self.exclusive(w);
        }
        match bits(w, 29, 27) {
            0b011 if bits(w, 25, 24) == 0 => {
                // LDR (literal), LDRSW (literal), PRFM (literal)
                let addr = pc.wrapping_add(sext((bits(w, 23, 5) as u64) << 2, 21));
                let rt = bits(w, 4, 0);
                match bits(w, 31, 30) {
                    0 => {
                        let v = self.load(addr, 4)?;
                        self.wx(rt, true, v);
                    }
                    1 => {
                        let v = self.load(addr, 8)?;
                        self.wx(rt, true, v);
                    }
                    2 => {
                        let v = self.load(addr, 4)?;
                        self.wx(rt, true, sext(v, 32));
                    }
                    _ => {}
                }
                Ok(())
            }
            0b101 => self.pair(w),
            0b111 => self.single(w),
            _ => Err(Trap::Unsupported),
        }
    }

    /// LDP, STP, LDPSW, LDNP, STNP.
    fn pair(&mut self, w: u32) -> R {
        let opc = bits(w, 31, 30);
        let load = bit(w, 22);
        let (size, signed) = match (opc, load) {
            (0, _) => (4u32, false),
            (1, true) => (4, true),
            (2, _) => (8, false),
            _ => return Err(Trap::Unsupported),
        };
        let idx = bits(w, 24, 23);
        if idx == 0 && signed {
            return Err(Trap::Unsupported); // no LDNPSW
        }
        let rt = bits(w, 4, 0);
        let rn = bits(w, 9, 5);
        let rt2 = bits(w, 14, 10);
        let wback = idx == 1 || idx == 3;
        if (load && rt == rt2) || (wback && rn != 31 && (rn == rt || rn == rt2)) {
            return Err(Trap::Unpredictable);
        }
        let off = sext(bits(w, 21, 15) as u64, 7) << size.trailing_zeros();
        let base = self.base(rn)?;
        let addr = if idx == 1 {
            base
        } else {
            base.wrapping_add(off)
        };
        let addr2 = addr.wrapping_add(size as u64);
        let sf = size == 8;
        if load {
            let (mut a, mut b) = (self.load(addr, size)?, self.load(addr2, size)?);
            if signed {
                (a, b) = (sext(a, 32), sext(b, 32));
            }
            self.wx(rt, true, a);
            self.wx(rt2, true, b);
        } else {
            let (a, b) = (self.rx(rt, sf), self.rx(rt2, sf));
            self.store_pair(addr, size, a, b)?;
        }
        if wback {
            self.wsp(rn, true, base.wrapping_add(off));
        }
        Ok(())
    }

    /// Single-register loads and stores: unsigned offset, unscaled,
    /// pre/post-index, unprivileged, register offset; and the LSE atomics.
    fn single(&mut self, w: u32) -> R {
        let size = bits(w, 31, 30);
        let opc = bits(w, 23, 22);
        let rt = bits(w, 4, 0);
        let rn = bits(w, 9, 5);
        let bytes = 1u32 << size;
        // (offset, writeback, post-index, PRFM allowed)
        let (offset, wback, post, prfm_ok) = match bits(w, 25, 24) {
            0b01 => ((bits(w, 21, 10) as u64) << size, false, false, true),
            0b00 if !bit(w, 21) => {
                let imm = sext(bits(w, 20, 12) as u64, 9);
                match bits(w, 11, 10) {
                    0 => (imm, false, false, true),
                    2 => (imm, false, false, false), // LDTR*/STTR*: EL0 runs them as LDR/STR
                    1 => (imm, true, true, false),
                    _ => (imm, true, false, false),
                }
            }
            0b00 if bits(w, 11, 10) == 2 => {
                let option = bits(w, 15, 13);
                if option & 2 == 0 {
                    return Err(Trap::Unsupported);
                }
                let lsl = if bit(w, 12) { size } else { 0 };
                (
                    extend(self.rx(bits(w, 20, 16), true), option, lsl),
                    false,
                    false,
                    true,
                )
            }
            0b00 if bits(w, 11, 10) == 0 => return self.atomic(w),
            _ => return Err(Trap::Unsupported),
        };
        // (store, signed, register width)
        let (store, signed, sf) = match (opc, size) {
            (0, _) => (true, false, size == 3),
            (1, _) => (false, false, size == 3),
            (2, 3) => {
                // PRFM / PRFUM: a hint. Pre/post-index forms are unallocated.
                return if prfm_ok {
                    Ok(())
                } else {
                    Err(Trap::Unsupported)
                };
            }
            (2, _) => (false, true, true),
            (3, 0 | 1) => (false, true, false),
            _ => return Err(Trap::Unsupported),
        };
        if wback && rn == rt && rn != 31 {
            return Err(Trap::Unpredictable);
        }
        let base = self.base(rn)?;
        let addr = if post {
            base
        } else {
            base.wrapping_add(offset)
        };
        if store {
            let v = self.rx(rt, sf);
            self.store(addr, bytes, v)?;
        } else {
            let mut v = self.load(addr, bytes)?;
            if signed {
                v = sext(v, bytes * 8);
            }
            self.wx(rt, sf, v);
        }
        if wback {
            self.wsp(rn, true, base.wrapping_add(offset));
        }
        Ok(())
    }

    /// LDADD, LDCLR, LDEOR, LDSET, LD{S,U}{MAX,MIN}, SWP, LDAPR (FEAT_LSE,
    /// FEAT_LRCPC), with single-core semantics. The address must be aligned.
    fn atomic(&mut self, w: u32) -> R {
        let size = bits(w, 31, 30);
        let bytes = 1u32 << size;
        let bitsz = bytes * 8;
        let rs = bits(w, 20, 16);
        let o3 = bit(w, 15);
        let opc = bits(w, 14, 12);
        let rn = bits(w, 9, 5);
        let rt = bits(w, 4, 0);
        let sf = size == 3;
        let addr = self.base(rn)?;
        Self::aligned(addr, bytes as u64)?;
        if o3 {
            match opc {
                0 => {
                    // SWP
                    let old = self.load(addr, bytes)?;
                    let new = self.rx(rs, sf);
                    self.store(addr, bytes, new)?;
                    self.wx(rt, sf, old);
                    return Ok(());
                }
                // LDAPR: A=1, R=0, Rs=11111
                4 if bits(w, 23, 22) == 0b10 && rs == 31 => {
                    let v = self.load(addr, bytes)?;
                    self.wx(rt, sf, v);
                    return Ok(());
                }
                _ => return Err(Trap::Unsupported),
            }
        }
        let old = self.load(addr, bytes)?;
        let s = self.rx(rs, sf) & ones(bitsz);
        let (so, ss) = (sext(old, bitsz) as i64, sext(s, bitsz) as i64);
        let new = match opc {
            0 => old.wrapping_add(s),
            1 => old & !s,
            2 => old ^ s,
            3 => old | s,
            4 => (so.max(ss)) as u64,
            5 => (so.min(ss)) as u64,
            6 => old.max(s),
            _ => old.min(s),
        };
        self.store(addr, bytes, new)?;
        self.wx(rt, sf, old);
        Ok(())
    }

    /// LDXR, STXR, LDAXR, STLXR, LDXP, STXP, LDAXP, STLXP, LDAR, STLR,
    /// LDLAR, STLLR, CAS*. One core: the exclusive monitor is a single
    /// (address, size) that a store-exclusive to exactly that block
    /// consumes; `CLREX` and every syscall clear it.
    fn exclusive(&mut self, w: u32) -> R {
        let size = bits(w, 31, 30);
        let o2 = bit(w, 23);
        let load = bit(w, 22);
        let o1 = bit(w, 21);
        let rs = bits(w, 20, 16);
        let rt2 = bits(w, 14, 10);
        let rn = bits(w, 9, 5);
        let rt = bits(w, 4, 0);
        let bytes = 1u32 << size;
        let sf = size == 3;
        match (o2, o1) {
            (false, false) => {
                if rt2 != 31 || (load && rs != 31) {
                    return Err(Trap::Unsupported);
                }
                if !load && (rs == rt || (rs == rn && rn != 31)) {
                    return Err(Trap::Unpredictable);
                }
                let addr = self.base(rn)?;
                Self::aligned(addr, bytes as u64)?;
                if load {
                    let v = self.load(addr, bytes)?;
                    self.monitor = Some((addr, bytes));
                    self.wx(rt, sf, v);
                } else {
                    let ok = self.monitor == Some((addr, bytes));
                    if ok {
                        let v = self.rx(rt, sf);
                        self.store(addr, bytes, v)?;
                    }
                    self.monitor = None;
                    self.wx(rs, false, (!ok) as u64);
                }
            }
            (false, true) => {
                if size < 2 {
                    return Err(Trap::Unsupported); // CASP
                }
                if load && rs != 31 {
                    return Err(Trap::Unsupported);
                }
                if (load && rt == rt2)
                    || (!load && (rs == rt || rs == rt2 || (rs == rn && rn != 31)))
                {
                    return Err(Trap::Unpredictable);
                }
                let addr = self.base(rn)?;
                let total = 2 * bytes;
                Self::aligned(addr, total as u64)?;
                let hi = addr.wrapping_add(bytes as u64);
                if load {
                    let (a, b) = (self.load(addr, bytes)?, self.load(hi, bytes)?);
                    self.monitor = Some((addr, total));
                    self.wx(rt, sf, a);
                    self.wx(rt2, sf, b);
                } else {
                    let ok = self.monitor == Some((addr, total));
                    if ok {
                        let (a, b) = (self.rx(rt, sf), self.rx(rt2, sf));
                        self.store_pair(addr, bytes, a, b)?;
                    }
                    self.monitor = None;
                    self.wx(rs, false, (!ok) as u64);
                }
            }
            (true, false) => {
                // LDAR, LDLAR, STLR, STLLR
                if rs != 31 || rt2 != 31 {
                    return Err(Trap::Unsupported);
                }
                let addr = self.base(rn)?;
                Self::aligned(addr, bytes as u64)?;
                if load {
                    let v = self.load(addr, bytes)?;
                    self.wx(rt, sf, v);
                } else {
                    let v = self.rx(rt, sf);
                    self.store(addr, bytes, v)?;
                }
            }
            (true, true) => {
                // CAS, CASA, CASL, CASAL (and the B/H forms)
                if rt2 != 31 {
                    return Err(Trap::Unsupported);
                }
                let addr = self.base(rn)?;
                Self::aligned(addr, bytes as u64)?;
                let old = self.load(addr, bytes)?;
                if old == self.rx(rs, sf) & ones(bytes * 8) {
                    let v = self.rx(rt, sf);
                    self.store(addr, bytes, v)?;
                }
                self.wx(rs, sf, old);
            }
        }
        Ok(())
    }

    fn dp_reg(&mut self, w: u32) -> R {
        let sf = bit(w, 31);
        let size = if sf { 64 } else { 32 };
        let rd = bits(w, 4, 0);
        let rn = bits(w, 9, 5);
        let rm = bits(w, 20, 16);
        let op2 = bits(w, 24, 21);
        if !bit(w, 28) {
            let imm6 = bits(w, 15, 10);
            if op2 & 8 == 0 {
                // AND, BIC, ORR, ORN, EOR, EON, ANDS, BICS (shifted register)
                if !sf && imm6 >= 32 {
                    return Err(Trap::Unsupported);
                }
                let mut b = shift(self.rx(rm, sf), bits(w, 23, 22), imm6, size);
                if bit(w, 21) {
                    b = !b & ones(size);
                }
                let a = self.rx(rn, sf);
                let r = match bits(w, 30, 29) {
                    0 | 3 => a & b,
                    1 => a | b,
                    _ => a ^ b,
                };
                if bits(w, 30, 29) == 3 {
                    self.set_nz(r, size);
                }
                self.wx(rd, sf, r);
            } else if op2 & 1 == 0 {
                // ADD, ADDS, SUB, SUBS (shifted register)
                let kind = bits(w, 23, 22);
                if kind == 3 || (!sf && imm6 >= 32) {
                    return Err(Trap::Unsupported);
                }
                let b = shift(self.rx(rm, sf), kind, imm6, size);
                self.add_sub(w, self.rx(rn, sf), b, false);
            } else {
                // ADD, ADDS, SUB, SUBS (extended register)
                let imm3 = bits(w, 12, 10);
                if bits(w, 23, 22) != 0 || imm3 > 4 {
                    return Err(Trap::Unsupported);
                }
                let b = extend(self.rx(rm, true), bits(w, 15, 13), imm3);
                self.add_sub(w, self.rsp(rn, sf), b, true);
            }
            return Ok(());
        }
        match op2 {
            // ADC, ADCS, SBC, SBCS
            0b0000 if bits(w, 15, 10) == 0 => {
                let sub = bit(w, 30);
                let b = self.rx(rm, sf);
                let (r, f) =
                    add_with_carry(self.rx(rn, sf), if sub { !b } else { b }, self.c, size);
                if bit(w, 29) {
                    self.set_nzcv(f);
                }
                self.wx(rd, sf, r);
            }
            // CCMN, CCMP (register, immediate)
            0b0010 => {
                if !bit(w, 29) || bit(w, 10) || bit(w, 4) {
                    return Err(Trap::Unsupported);
                }
                if self.cond(bits(w, 15, 12)) {
                    let sub = bit(w, 30);
                    let b = if bit(w, 11) {
                        rm as u64
                    } else {
                        self.rx(rm, sf)
                    };
                    let (_, f) =
                        add_with_carry(self.rx(rn, sf), if sub { !b } else { b }, sub, size);
                    self.set_nzcv(f);
                } else {
                    let f = bits(w, 3, 0);
                    self.set_nzcv([bit(f, 3), bit(f, 2), bit(f, 1), bit(f, 0)]);
                }
            }
            // CSEL, CSINC, CSINV, CSNEG
            0b0100 => {
                let o = bits(w, 11, 10);
                if bit(w, 29) || o > 1 {
                    return Err(Trap::Unsupported);
                }
                let r = if self.cond(bits(w, 15, 12)) {
                    self.rx(rn, sf)
                } else {
                    let b = self.rx(rm, sf);
                    match (bit(w, 30), o) {
                        (false, 0) => b,
                        (false, _) => b.wrapping_add(1),
                        (true, 0) => !b,
                        (true, _) => b.wrapping_neg(),
                    }
                };
                self.wx(rd, sf, r);
            }
            0b0110 if !bit(w, 30) => {
                // Data-processing (2 source)
                if bit(w, 29) {
                    return Err(Trap::Unsupported);
                }
                let a = self.rx(rn, sf);
                let b = self.rx(rm, sf);
                let r = match bits(w, 15, 10) {
                    // UDIV, SDIV: x / 0 = 0, INT_MIN / -1 = INT_MIN.
                    0b000010 => a.checked_div(b).unwrap_or(0),
                    0b000011 => {
                        let (x, y) = (sext(a, size) as i64, sext(b, size) as i64);
                        if y == 0 {
                            0
                        } else if sf {
                            x.wrapping_div(y) as u64
                        } else {
                            (x as i32).wrapping_div(y as i32) as u32 as u64
                        }
                    }
                    k @ 0b001000..=0b001011 => shift(a, k & 3, (b % size as u64) as u32, size),
                    _ => return Err(Trap::Unsupported),
                };
                self.wx(rd, sf, r);
            }
            0b0110 => {
                // Data-processing (1 source)
                if bit(w, 29) || rm != 0 {
                    return Err(Trap::Unsupported);
                }
                let a = self.rx(rn, sf);
                let r = match (bits(w, 15, 10), sf) {
                    (0, _) => a.reverse_bits() >> (64 - size),
                    (1, _) => {
                        let m = 0x00FF_00FF_00FF_00FFu64;
                        ((a & m) << 8) | ((a >> 8) & m)
                    }
                    (2, false) => (a as u32).swap_bytes() as u64,
                    (2, true) => {
                        ((a as u32).swap_bytes() as u64)
                            | (((a >> 32) as u32).swap_bytes() as u64) << 32
                    }
                    (3, true) => a.swap_bytes(),
                    (4, _) => (a.leading_zeros() - (64 - size)) as u64,
                    (5, _) => {
                        // CLS: leading bits equal to the sign bit, excluding it.
                        let s = sext(a, size);
                        let t = if (s as i64) < 0 { !s } else { s };
                        (t.leading_zeros() - 1 - (64 - size)) as u64
                    }
                    _ => return Err(Trap::Unsupported),
                };
                self.wx(rd, sf, r);
            }
            0b1000..=0b1111 => {
                // Data-processing (3 source)
                if bits(w, 30, 29) != 0 {
                    return Err(Trap::Unsupported);
                }
                let ra = self.rx(bits(w, 14, 10), sf);
                let a = self.rx(rn, sf);
                let b = self.rx(rm, sf);
                let sub = bit(w, 15);
                let addsub = |acc: u64, p: u64| {
                    if sub {
                        acc.wrapping_sub(p)
                    } else {
                        acc.wrapping_add(p)
                    }
                };
                // SMULH and UMULH: Ra is "should be 11111"; other values
                // are constrained unpredictable.
                if matches!(bits(w, 23, 21), 0b010 | 0b110) && !sub && sf && bits(w, 14, 10) != 31 {
                    return Err(Trap::Unpredictable);
                }
                let r = match (bits(w, 23, 21), sub, sf) {
                    (0b000, _, _) => addsub(ra, a.wrapping_mul(b)),
                    (0b001, _, true) => addsub(
                        ra,
                        (sext(a, 32) as i64).wrapping_mul(sext(b, 32) as i64) as u64,
                    ),
                    (0b101, _, true) => addsub(ra, (a & 0xFFFF_FFFF) * (b & 0xFFFF_FFFF)),
                    (0b010, false, true) => ((a as i64 as i128 * b as i64 as i128) >> 64) as u64,
                    (0b110, false, true) => ((a as u128 * b as u128) >> 64) as u64,
                    _ => return Err(Trap::Unsupported),
                };
                self.wx(rd, sf, r);
            }
            _ => return Err(Trap::Unsupported),
        }
        Ok(())
    }

    /// The tail of ADD/ADDS/SUB/SUBS (register forms). `sp_dest`: the
    /// extended form, whose non-flag-setting Rd 31 is SP.
    fn add_sub(&mut self, w: u32, a: u64, b: u64, sp_dest: bool) {
        let sf = bit(w, 31);
        let size = if sf { 64 } else { 32 };
        let sub = bit(w, 30);
        let rd = bits(w, 4, 0);
        let (r, f) = add_with_carry(a, if sub { !b } else { b }, sub, size);
        if bit(w, 29) {
            self.set_nzcv(f);
            self.wx(rd, sf, r);
        } else if sp_dest {
            self.wsp(rd, sf, r);
        } else {
            self.wx(rd, sf, r);
        }
    }
}
