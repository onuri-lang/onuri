//! Hand-written A64 encoders for the tests, transcribed from the encoding
//! diagrams of the Arm ARM (DDI 0487, C4). They are a second reading of the
//! manual, independent of the simulator's decoder and of `cg-a64`;
//! `insn.rs::encoders_match_known_words` pins them to words a GNU
//! assembler produces.
#![allow(dead_code, clippy::too_many_arguments)]

use a64_sim::mem::{PROT_EXEC, PROT_READ, PROT_WRITE};
use a64_sim::{Config, Machine, Stop};

pub const CODE: u64 = 0x10000;
pub const DATA: u64 = 0x40000;
pub const DATA_LEN: u64 = 0x10000;
pub const BRK0: u32 = 0xD420_0000;
pub const SVC0: u32 = 0xD400_0001;
pub const XZR: u32 = 31;
pub const SP: u32 = 31;

pub fn b(x: bool) -> u32 {
    x as u32
}

// Data processing (immediate)
pub fn movz(sf: bool, rd: u32, imm: u32, hw: u32) -> u32 {
    b(sf) << 31 | 0b10 << 29 | 0b100101 << 23 | hw << 21 | imm << 5 | rd
}
pub fn movn(sf: bool, rd: u32, imm: u32, hw: u32) -> u32 {
    b(sf) << 31 | 0b100101 << 23 | hw << 21 | imm << 5 | rd
}
pub fn movk(sf: bool, rd: u32, imm: u32, hw: u32) -> u32 {
    b(sf) << 31 | 0b11 << 29 | 0b100101 << 23 | hw << 21 | imm << 5 | rd
}
pub fn add_imm(sf: bool, sub: bool, s: bool, rd: u32, rn: u32, imm12: u32, lsl12: bool) -> u32 {
    b(sf) << 31
        | b(sub) << 30
        | b(s) << 29
        | 0b100010 << 23
        | b(lsl12) << 22
        | imm12 << 10
        | rn << 5
        | rd
}
/// opc: 0 AND, 1 ORR, 2 EOR, 3 ANDS.
pub fn log_imm(sf: bool, opc: u32, rd: u32, rn: u32, n: u32, immr: u32, imms: u32) -> u32 {
    b(sf) << 31 | opc << 29 | 0b100100 << 23 | n << 22 | immr << 16 | imms << 10 | rn << 5 | rd
}
/// opc: 0 SBFM, 1 BFM, 2 UBFM.
pub fn bfm(sf: bool, opc: u32, rd: u32, rn: u32, immr: u32, imms: u32) -> u32 {
    b(sf) << 31 | opc << 29 | 0b100110 << 23 | b(sf) << 22 | immr << 16 | imms << 10 | rn << 5 | rd
}
pub fn extr(sf: bool, rd: u32, rn: u32, rm: u32, lsb: u32) -> u32 {
    b(sf) << 31 | 0b100111 << 23 | b(sf) << 22 | rm << 16 | lsb << 10 | rn << 5 | rd
}
/// ADR (page false) or ADRP (page true), `imm` in bytes or pages.
pub fn adr(page: bool, rd: u32, imm: i64) -> u32 {
    let imm = imm as u32 & 0x1F_FFFF;
    b(page) << 31 | (imm & 3) << 29 | 0b10000 << 24 | (imm >> 2) << 5 | rd
}

// Data processing (register)
/// shift: 0 LSL, 1 LSR, 2 ASR.
pub fn add_sreg(
    sf: bool,
    sub: bool,
    s: bool,
    rd: u32,
    rn: u32,
    rm: u32,
    shift: u32,
    amt: u32,
) -> u32 {
    b(sf) << 31
        | b(sub) << 30
        | b(s) << 29
        | 0b01011 << 24
        | shift << 22
        | rm << 16
        | amt << 10
        | rn << 5
        | rd
}
/// option: 0 UXTB .. 3 UXTX, 4 SXTB .. 7 SXTX.
pub fn add_ereg(
    sf: bool,
    sub: bool,
    s: bool,
    rd: u32,
    rn: u32,
    rm: u32,
    option: u32,
    imm3: u32,
) -> u32 {
    b(sf) << 31
        | b(sub) << 30
        | b(s) << 29
        | 0b01011 << 24
        | 1 << 21
        | rm << 16
        | option << 13
        | imm3 << 10
        | rn << 5
        | rd
}
/// opc: 0 AND, 1 ORR, 2 EOR, 3 ANDS; `n` inverts Rm (BIC, ORN, EON, BICS);
/// shift: 0 LSL, 1 LSR, 2 ASR, 3 ROR.
pub fn log_sreg(
    sf: bool,
    opc: u32,
    n: bool,
    rd: u32,
    rn: u32,
    rm: u32,
    shift: u32,
    amt: u32,
) -> u32 {
    b(sf) << 31
        | opc << 29
        | 0b01010 << 24
        | shift << 22
        | b(n) << 21
        | rm << 16
        | amt << 10
        | rn << 5
        | rd
}
pub fn adc(sf: bool, sub: bool, s: bool, rd: u32, rn: u32, rm: u32) -> u32 {
    b(sf) << 31 | b(sub) << 30 | b(s) << 29 | 0b11010000 << 21 | rm << 16 | rn << 5 | rd
}
/// opcode: 2 UDIV, 3 SDIV, 8 LSLV, 9 LSRV, 10 ASRV, 11 RORV.
pub fn dp2(sf: bool, opcode: u32, rd: u32, rn: u32, rm: u32) -> u32 {
    b(sf) << 31 | 0b11010110 << 21 | rm << 16 | opcode << 10 | rn << 5 | rd
}
/// opcode: 0 RBIT, 1 REV16, 2 REV32/REV(W), 3 REV, 4 CLZ, 5 CLS.
pub fn dp1(sf: bool, opcode: u32, rd: u32, rn: u32) -> u32 {
    b(sf) << 31 | 1 << 30 | 0b11010110 << 21 | opcode << 10 | rn << 5 | rd
}
/// (op31, o0): (0,0) MADD, (0,1) MSUB, (1,0) SMADDL, (1,1) SMSUBL,
/// (2,0) SMULH, (5,0) UMADDL, (5,1) UMSUBL, (6,0) UMULH.
pub fn dp3(sf: bool, op31: u32, o0: bool, rd: u32, rn: u32, rm: u32, ra: u32) -> u32 {
    b(sf) << 31 | 0b11011 << 24 | op31 << 21 | rm << 16 | b(o0) << 15 | ra << 10 | rn << 5 | rd
}
/// (op, o2): (0,0) CSEL, (0,1) CSINC, (1,0) CSINV, (1,1) CSNEG.
pub fn csel(sf: bool, op: u32, o2: u32, rd: u32, rn: u32, rm: u32, cond: u32) -> u32 {
    b(sf) << 31 | op << 30 | 0b11010100 << 21 | rm << 16 | cond << 12 | o2 << 10 | rn << 5 | rd
}
/// CCMN (sub false) / CCMP (sub true); `imm`: `rm` is a 5-bit immediate.
pub fn ccmp(sf: bool, sub: bool, rn: u32, rm: u32, imm: bool, nzcv: u32, cond: u32) -> u32 {
    b(sf) << 31
        | b(sub) << 30
        | 1 << 29
        | 0b11010010 << 21
        | rm << 16
        | cond << 12
        | b(imm) << 11
        | rn << 5
        | nzcv
}

// Loads and stores
/// size: 0 B, 1 H, 2 W, 3 X; opc: 0 store, 1 load, 2 load signed to X,
/// 3 load signed to W.
pub fn ldst_uimm(size: u32, opc: u32, rt: u32, rn: u32, imm12: u32) -> u32 {
    size << 30 | 0b111001 << 24 | opc << 22 | imm12 << 10 | rn << 5 | rt
}
/// kind: 0 unscaled, 1 post-index, 2 unprivileged, 3 pre-index.
pub fn ldst_imm9(size: u32, opc: u32, rt: u32, rn: u32, imm9: i32, kind: u32) -> u32 {
    size << 30
        | 0b111000 << 24
        | opc << 22
        | (imm9 as u32 & 0x1FF) << 12
        | kind << 10
        | rn << 5
        | rt
}
pub fn ldst_reg(size: u32, opc: u32, rt: u32, rn: u32, rm: u32, option: u32, s: bool) -> u32 {
    size << 30
        | 0b111000 << 24
        | opc << 22
        | 1 << 21
        | rm << 16
        | option << 13
        | b(s) << 12
        | 0b10 << 10
        | rn << 5
        | rt
}
/// opc: 0 W, 1 LDPSW, 2 X; idx: 0 non-temporal, 1 post, 2 offset, 3 pre.
pub fn ldstp(opc: u32, load: bool, idx: u32, rt: u32, rt2: u32, rn: u32, imm7: i32) -> u32 {
    opc << 30
        | 0b101 << 27
        | idx << 23
        | b(load) << 22
        | (imm7 as u32 & 0x7F) << 15
        | rt2 << 10
        | rn << 5
        | rt
}
/// opc: 0 LDR W, 1 LDR X, 2 LDRSW, 3 PRFM; `imm19` in words.
pub fn ldr_lit(opc: u32, rt: u32, imm19: i32) -> u32 {
    opc << 30 | 0b011000 << 24 | (imm19 as u32 & 0x7FFFF) << 5 | rt
}
pub fn excl(
    size: u32,
    o2: bool,
    load: bool,
    o1: bool,
    rs: u32,
    o0: bool,
    rt2: u32,
    rn: u32,
    rt: u32,
) -> u32 {
    size << 30
        | 0b001000 << 24
        | b(o2) << 23
        | b(load) << 22
        | b(o1) << 21
        | rs << 16
        | b(o0) << 15
        | rt2 << 10
        | rn << 5
        | rt
}
pub fn ldxr(size: u32, rt: u32, rn: u32) -> u32 {
    excl(size, false, true, false, 31, false, 31, rn, rt)
}
pub fn stxr(size: u32, rs: u32, rt: u32, rn: u32) -> u32 {
    excl(size, false, false, false, rs, false, 31, rn, rt)
}
/// opc (o3 = 0): 0 LDADD, 1 LDCLR, 2 LDEOR, 3 LDSET, 4 LDSMAX, 5 LDSMIN,
/// 6 LDUMAX, 7 LDUMIN; o3 = 1, opc 0: SWP.
pub fn atomic(size: u32, o3: bool, opc: u32, rs: u32, rn: u32, rt: u32) -> u32 {
    size << 30 | 0b111000 << 24 | 1 << 21 | rs << 16 | b(o3) << 15 | opc << 12 | rn << 5 | rt
}

// Branches and system
pub fn b_imm(link: bool, words: i32) -> u32 {
    b(link) << 31 | 0b00101 << 26 | (words as u32 & 0x3FF_FFFF)
}
pub fn bcond(cond: u32, words: i32) -> u32 {
    0b0101_0100 << 24 | (words as u32 & 0x7FFFF) << 5 | cond
}
pub fn cbz(sf: bool, nz: bool, rt: u32, words: i32) -> u32 {
    b(sf) << 31 | 0b011010 << 25 | b(nz) << 24 | (words as u32 & 0x7FFFF) << 5 | rt
}
pub fn tbz(bit: u32, nz: bool, rt: u32, words: i32) -> u32 {
    (bit >> 5) << 31
        | 0b011011 << 25
        | b(nz) << 24
        | (bit & 31) << 19
        | (words as u32 & 0x3FFF) << 5
        | rt
}
/// opc: 0 BR, 1 BLR, 2 RET.
pub fn br(opc: u32, rn: u32) -> u32 {
    0b1101011 << 25 | opc << 21 | 0b11111 << 16 | rn << 5
}
pub fn brk(imm: u32) -> u32 {
    BRK0 | imm << 5
}
pub const TPIDR_EL0: (u32, u32, u32, u32, u32) = (3, 3, 13, 0, 2);
pub const NZCV: (u32, u32, u32, u32, u32) = (3, 3, 4, 2, 0);
/// MRS/MSR operand fields (op0, op1, CRn, CRm, op2) in bits 20..5.
fn sysreg(r: (u32, u32, u32, u32, u32)) -> u32 {
    r.0 << 19 | r.1 << 16 | r.2 << 12 | r.3 << 8 | r.4 << 5
}
pub fn mrs(rt: u32, r: (u32, u32, u32, u32, u32)) -> u32 {
    0xD500_0000 | 1 << 21 | sysreg(r) | rt
}
pub fn msr(r: (u32, u32, u32, u32, u32), rt: u32) -> u32 {
    0xD500_0000 | sysreg(r) | rt
}

/// A machine with `words` then `BRK #0` at CODE (read/execute), DATA
/// mapped read/write and SP in the middle of it.
pub fn machine(words: &[u32]) -> Machine {
    let mut m = Machine::new(Config::default());
    let mut img: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    img.extend(BRK0.to_le_bytes());
    m.load_raw(CODE, &img, 0, PROT_READ | PROT_EXEC).unwrap();
    assert!(m.mem.map(DATA, DATA_LEN, PROT_READ | PROT_WRITE));
    m.sp = DATA + DATA_LEN / 2;
    m
}

/// Runs `words` with registers preset; asserts it reaches the final BRK.
pub fn exec(words: &[u32], regs: &[(usize, u64)]) -> Machine {
    let mut m = machine(words);
    for &(r, v) in regs {
        m.x[r] = v;
    }
    let stop = m.run(10_000);
    let end = CODE + 4 * words.len() as u64;
    assert_eq!(stop, Stop::Breakpoint { pc: end, imm: 0 }, "{stop}");
    m
}

/// Runs until something other than the final BRK stops it.
pub fn stop_of(words: &[u32], regs: &[(usize, u64)]) -> (Machine, Stop) {
    let mut m = machine(words);
    for &(r, v) in regs {
        m.x[r] = v;
    }
    let stop = m.run(10_000);
    (m, stop)
}

pub fn peek(m: &Machine, addr: u64, n: usize) -> u64 {
    let mut buf = [0u8; 8];
    m.mem.read(addr, &mut buf[..n], PROT_READ).unwrap();
    u64::from_le_bytes(buf)
}

pub fn poke(m: &mut Machine, addr: u64, bytes: &[u8]) {
    m.mem.write(addr, bytes, false).unwrap();
}
