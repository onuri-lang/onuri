//! A static AArch64 test host for the JNI library (criterion 1c, ADR-0024,
//! ADR-0031),
//! assembled here with `cg_a64::asm`, so it runs where no arm64 toolchain or
//! JDK is installed: on a64-sim and under `qemu-aarch64`.
//!
//! The host is one `ET_EXEC` file. Its own two segments hold the code and the
//! data; the library's load segments follow at a 64 KiB-aligned file offset
//! and are mapped at `SO_BASE` plus their own addresses, as a loader would
//! map them. The library has no imports and no relocations (checked by
//! `jni_roundtrip.rs`), so mapping it is all a loader does for it, and its
//! exports are at `SO_BASE` plus their symbol values.
//!
//! The data segment holds a `JNIEnv` and a `JavaVM` laid out as in jni.h
//! (each a pointer to its function table), whose slots point at small mock
//! JNI functions in the host's code. Every slot the library does not need
//! points at a stub that exits with status 99, so a call of a wrong slot is
//! caught. The mocks check that the `JNIEnv` (or `JavaVM`) passed back is the
//! host's (else exit 97) and that no function but `ExceptionCheck` is called
//! with an exception pending (else exit 98, as CheckJNI aborts). They return
//! junk above every `jint` and `jboolean` result and in X1–X17, as a C callee
//! may. A Java string is an object `{ len: u32, pad: u32, units: [u16] }` and
//! its handle is its address.
//!
//! The generated `JNI_OnLoad` runs its checks against simple mocks: one
//! class handle for every `FindClass`, one app class loader (`LOADER`) that
//! is neither the platform loader (`PLATFORM`) nor an instance of anything
//! `IsInstanceOf` is asked about, a reflected method (`REFL`) whose
//! declaring class is the class, and `NewGlobalRef` as the identity.
//! `RegisterNatives` takes exactly one method and records its `fnPtr`.
//!
//! `_start` calls `JNI_OnLoad(vm, NULL)` (must return `JNI_VERSION_1_6`),
//! checks that it registered two natives, calls the first (`loaded()`, must
//! be 1), then the second (`echo`) on every case, and writes one byte per
//! check to stdout, then a newline, and exits 0: `P` passed, `F` failed, `X`
//! a callee-saved register (X25–X28) changed. A case expects either the same
//! text back as a new string, or null with the `IllegalArgumentException`
//! that `ThrowNew` raised pending.

#![allow(dead_code)]

use cg_a64::alias;
use cg_a64::asm::{Asm, Label};
use cg_a64::{AddSub, Addr, Cond, Inst, LogicOp, MemOp, Reg, Shift, Width};

use super::{ENV_FNS, VM_FNS};

const TEXT: u64 = 0x40_0000;
const DATA: u64 = 0x60_0000;
pub const SO_BASE: u64 = 0x1000_0000;

// Data segment offsets.
const D_ENV: u64 = 0x0;
const D_VM: u64 = 0x8;
const D_PENDING: u64 = 0x10;
const D_ARENA: u64 = 0x18;
const D_CLS: u64 = 0x20;
const D_LOADER: u64 = 0x28;
const D_PLATFORM: u64 = 0x30;
const D_REFL: u64 = 0x38;
const D_MID: u64 = 0x40;
/// How many natives `RegisterNatives` recorded, then their `fnPtr`s.
const D_REGN: u64 = 0x48;
const D_REG: u64 = 0x50;
const D_ENV_TABLE: u64 = 0x100;
const D_VM_TABLE: u64 = 0x900;
const D_OUT: u64 = 0xA00;
const D_CASES: u64 = 0x1000;
/// Room for the strings `NewString` makes.
const ARENA: u64 = 0x4_0000;

const ENV: u64 = DATA + D_ENV;
const VM: u64 = DATA + D_VM;
const CLS: u64 = DATA + D_CLS;
const LOADER: u64 = DATA + D_LOADER;
const PLATFORM: u64 = DATA + D_PLATFORM;
const REFL: u64 = DATA + D_REFL;
const MID: u64 = DATA + D_MID;
const JUNK_HI: u64 = 0x5a5a_a5a5_0000_0000;

/// What one `echo` case expects.
#[derive(Clone, Debug)]
pub enum Expect {
    /// A new string with the same UTF-16 units.
    Same,
    /// Null, with `IllegalArgumentException` pending.
    Throws,
}

const fn x(n: u8) -> Reg {
    match Reg::x(n) {
        Some(r) => r,
        None => panic!("register"),
    }
}

/// `cg_a64::asm` with the few forms the host needs.
struct A(Asm);

impl A {
    fn i(&mut self, i: Inst) {
        self.0.emit(i).unwrap();
    }
    fn mov(&mut self, rd: Reg, v: u64) {
        for i in alias::mov_imm(Width::X, rd, v).unwrap() {
            self.i(i);
        }
    }
    fn mov_reg(&mut self, rd: Reg, rm: Reg) {
        self.i(alias::mov(Width::X, rd, rm));
    }
    fn ld(&mut self, op: MemOp, rt: Reg, rn: Reg, off: u32) {
        self.i(Inst::Ldst {
            op,
            rt,
            addr: Addr::Uimm { rn, off },
        });
    }
    /// Post-indexed access: `[rn], #step`.
    fn ld_post(&mut self, op: MemOp, rt: Reg, rn: Reg, step: i32) {
        self.i(Inst::Ldst {
            op,
            rt,
            addr: Addr::PostIndex { rn, off: step },
        });
    }
    fn addsub(&mut self, op: AddSub, s: bool, rd: Reg, rn: Reg, imm: u32) {
        self.i(Inst::AddSubImm {
            op,
            s,
            w: Width::X,
            rd,
            rn,
            imm,
        });
    }
    fn add(&mut self, rd: Reg, rn: Reg, imm: u32) {
        self.addsub(AddSub::Add, false, rd, rn, imm);
    }
    fn add_reg(&mut self, rd: Reg, rn: Reg, rm: Reg, lsl: u8) {
        self.i(Inst::AddSubShifted {
            op: AddSub::Add,
            s: false,
            w: Width::X,
            rd,
            rn,
            rm,
            shift: Shift::Lsl,
            amount: lsl,
        });
    }
    fn cmp(&mut self, rn: Reg, rm: Reg) {
        self.i(alias::cmp(Width::X, rn, rm));
    }
    fn cmp_imm(&mut self, rn: Reg, imm: u32) {
        self.i(alias::cmp_imm(Width::X, rn, imm));
    }
    fn b(&mut self, l: Label) {
        self.0.branch(Inst::B { offset: 0 }, l).unwrap();
    }
    fn bc(&mut self, cond: Cond, l: Label) {
        self.0.branch(Inst::BCond { cond, offset: 0 }, l).unwrap();
    }
    fn cbz(&mut self, nz: bool, rt: Reg, l: Label) {
        self.0
            .branch(
                Inst::Cbz {
                    nz,
                    w: Width::X,
                    rt,
                    offset: 0,
                },
                l,
            )
            .unwrap();
    }
    fn orr(&mut self, w: Width, rd: Reg, rn: Reg, rm: Reg) {
        self.i(Inst::LogicalShifted {
            op: LogicOp::Orr,
            invert: false,
            w,
            rd,
            rn,
            rm,
            shift: Shift::Lsl,
            amount: 0,
        });
    }
    fn and_imm(&mut self, w: Width, rd: Reg, rn: Reg, imm: u64) {
        self.i(Inst::LogicalImm {
            op: LogicOp::And,
            w,
            rd,
            rn,
            imm,
        });
    }
    fn label(&mut self) -> Label {
        self.0.label()
    }
    fn bind(&mut self, l: Label) {
        self.0.bind(l).unwrap();
    }
    fn exit(&mut self, code: u64) {
        self.mov(x(0), code);
        self.mov(x(8), 94); // exit_group
        self.i(Inst::Svc { imm: 0 });
    }
    /// `x9` = the data segment.
    fn data(&mut self) {
        self.mov(x(9), DATA);
    }
    /// Junk in X1–X17 and above a result of `bits` (0: void, 64: a pointer).
    fn junk_ret(&mut self, bits: u32) {
        self.mov(x(10), JUNK_HI);
        match bits {
            8 => {
                self.and_imm(Width::X, x(0), x(0), 0xff);
                self.mov(x(11), JUNK_HI | 0xff00);
                self.orr(Width::X, x(0), x(0), x(11));
            }
            32 => {
                self.orr(Width::W, x(0), Reg::ZR, x(0)); // zero-extend W0
                self.orr(Width::X, x(0), x(0), x(10));
            }
            0 => self.mov_reg(x(0), x(10)),
            _ => {}
        }
        for k in 1..=17 {
            if k != 10 {
                self.mov_reg(x(k), x(10));
            }
        }
        self.mov_reg(x(10), x(1));
        self.i(alias::ret());
    }
    /// The checks every mock makes on entry: its first argument is `want`,
    /// and (unless `exempt`) no exception is pending.
    fn entry(&mut self, want: u64, exempt: bool, bad_env: Label, pending: Label) {
        self.mov(x(9), want);
        self.cmp(x(0), x(9));
        self.bc(Cond::Ne, bad_env);
        if !exempt {
            self.data();
            self.ld(MemOp::Ldr64, x(9), x(9), D_PENDING as u32);
            self.cbz(true, x(9), pending);
        }
    }
}

/// The host executable: `cases` are Java strings (UTF-16) and what `echo`
/// must do with each. `so` is the library file.
pub fn build(so: &[u8], cases: &[(Vec<u16>, Expect)], exports: impl Fn(&str) -> u64) -> Vec<u8> {
    let mut a = A(Asm::new());
    let (bad_env, pending, unexpected, bad_arg) = (a.label(), a.label(), a.label(), a.label());
    let start = a.label();
    a.b(start);

    // GetStringLength(env, s)
    let get_length = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.ld(MemOp::Ldr32, x(0), x(1), 0);
    a.junk_ret(32);

    // GetStringRegion(env, s, start, len, buf)
    let get_region = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    let (oob, copy, done) = (a.label(), a.label(), a.label());
    a.i(alias::sxtw(x(2), x(2)));
    a.i(alias::sxtw(x(3), x(3)));
    a.cmp_imm(x(2), 0);
    a.bc(Cond::Lt, oob);
    a.cmp_imm(x(3), 0);
    a.bc(Cond::Lt, oob);
    a.ld(MemOp::Ldr32, x(11), x(1), 0);
    a.add_reg(x(12), x(2), x(3), 0);
    a.cmp(x(12), x(11));
    a.bc(Cond::Hi, oob);
    a.add(x(13), x(1), 8);
    a.add_reg(x(13), x(13), x(2), 1);
    a.bind(copy);
    a.cbz(false, x(3), done);
    a.ld_post(MemOp::Ldrh, x(14), x(13), 2);
    a.ld_post(MemOp::Strh, x(14), x(4), 2);
    a.addsub(AddSub::Sub, false, x(3), x(3), 1);
    a.b(copy);
    a.bind(oob);
    a.data();
    a.mov(x(11), 1); // StringIndexOutOfBoundsException
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: x(11),
        addr: Addr::Uimm {
            rn: x(9),
            off: D_PENDING as u32,
        },
    });
    a.bind(done);
    a.junk_ret(0);

    // NewString(env, buf, len)
    let new_string = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    let (copy, done) = (a.label(), a.label());
    a.i(alias::sxtw(x(2), x(2)));
    a.cmp_imm(x(2), 0);
    a.bc(Cond::Lt, bad_arg);
    a.data();
    a.ld(MemOp::Ldr64, x(11), x(9), D_ARENA as u32);
    a.i(Inst::Ldst {
        op: MemOp::Str32,
        rt: x(2),
        addr: Addr::base(x(11)),
    });
    a.add(x(12), x(11), 8);
    a.bind(copy);
    a.cbz(false, x(2), done);
    a.ld_post(MemOp::Ldrh, x(14), x(1), 2);
    a.ld_post(MemOp::Strh, x(14), x(12), 2);
    a.addsub(AddSub::Sub, false, x(2), x(2), 1);
    a.b(copy);
    a.bind(done);
    a.add(x(12), x(12), 7);
    a.and_imm(Width::X, x(12), x(12), !7);
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: x(12),
        addr: Addr::Uimm {
            rn: x(9),
            off: D_ARENA as u32,
        },
    });
    a.mov_reg(x(0), x(11));
    a.junk_ret(64);

    // ExceptionCheck(env): exempt.
    let exception_check = a.0.here() as u64;
    a.entry(ENV, true, bad_env, pending);
    a.data();
    a.ld(MemOp::Ldr64, x(0), x(9), D_PENDING as u32);
    a.cmp_imm(x(0), 0);
    a.i(alias::cset(Width::W, x(0), Cond::Ne).unwrap());
    a.junk_ret(8);

    // FindClass(env, name): any name, one class handle.
    let find_class = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.mov(x(0), CLS);
    a.junk_ret(64);

    // ThrowNew(env, cls, msg): IllegalArgumentException is 2.
    let throw_new = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.mov(x(9), CLS);
    a.cmp(x(1), x(9));
    a.bc(Cond::Ne, bad_arg);
    a.data();
    a.mov(x(11), 2);
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: x(11),
        addr: Addr::Uimm {
            rn: x(9),
            off: D_PENDING as u32,
        },
    });
    a.mov(x(0), 0);
    a.junk_ret(32);

    // A mock that returns the constant `v` as a result of `bits` (64: a
    // reference or id; 32: a `jint`).
    let konst = |a: &mut A, v: u64, bits: u32| -> u64 {
        let at = a.0.here() as u64;
        a.entry(ENV, false, bad_env, pending);
        a.mov(x(0), v);
        a.junk_ret(bits);
        at
    };
    let ensure_capacity = konst(&mut a, 0, 32);
    let get_method_id = konst(&mut a, MID, 64);
    let call_static_object = konst(&mut a, PLATFORM, 64);
    let to_reflected = konst(&mut a, REFL, 64);

    // CallObjectMethodA(env, obj, mid, args): `getDeclaringClass` of the
    // reflected method is the class; `getClassLoader` of anything is LOADER.
    let call_object = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    let not_refl = a.label();
    a.mov(x(9), REFL);
    a.cmp(x(1), x(9));
    a.bc(Cond::Ne, not_refl);
    a.mov(x(0), CLS);
    a.junk_ret(64);
    a.bind(not_refl);
    a.mov(x(0), LOADER);
    a.junk_ret(64);

    // IsSameObject(env, a, b): a == b.
    let is_same = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.cmp(x(1), x(2));
    a.i(alias::cset(Width::W, x(0), Cond::Eq).unwrap());
    a.junk_ret(8);

    // IsInstanceOf(env, obj, cls): every object but the loader.
    let is_instance = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.mov(x(9), LOADER);
    a.cmp(x(1), x(9));
    a.i(alias::cset(Width::W, x(0), Cond::Ne).unwrap());
    a.junk_ret(8);

    // IsAssignableFrom(env, sub, sup): the one class handle is every class, so yes
    // (`jni::throw_new` asks whether its class is a `Throwable`).
    let is_assignable = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.mov(x(0), 1);
    a.junk_ret(8);

    // NewGlobalRef(env, obj): obj.
    let new_global = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.mov_reg(x(0), x(1));
    a.junk_ret(64);

    // DeleteLocalRef(env, obj): exempt.
    let delete_local = a.0.here() as u64;
    a.entry(ENV, true, bad_env, pending);
    a.junk_ret(0);

    // RegisterNatives(env, cls, methods, 1): records `methods[0].fnPtr`.
    let register = a.0.here() as u64;
    a.entry(ENV, false, bad_env, pending);
    a.i(alias::sxtw(x(3), x(3)));
    a.cmp_imm(x(3), 1);
    a.bc(Cond::Ne, bad_arg);
    a.mov(x(9), CLS);
    a.cmp(x(1), x(9));
    a.bc(Cond::Ne, bad_arg);
    a.data();
    a.ld(MemOp::Ldr64, x(11), x(9), D_REGN as u32);
    a.cmp_imm(x(11), 4);
    a.bc(Cond::Hs, bad_arg);
    a.ld(MemOp::Ldr64, x(12), x(2), 16);
    a.add(x(13), x(9), D_REG as u32);
    a.add_reg(x(13), x(13), x(11), 3);
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: x(12),
        addr: Addr::base(x(13)),
    });
    a.add(x(11), x(11), 1);
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: x(11),
        addr: Addr::Uimm {
            rn: x(9),
            off: D_REGN as u32,
        },
    });
    a.mov(x(0), 0);
    a.junk_ret(32);

    // GetEnv(vm, penv, version): JNI_EVERSION above 1.6.
    let get_env = a.0.here() as u64;
    a.entry(VM, true, bad_env, pending);
    let refuse = a.label();
    a.i(alias::sxtw(x(2), x(2)));
    a.mov(x(11), 0x10006);
    a.cmp(x(2), x(11));
    a.bc(Cond::Gt, refuse);
    a.mov(x(11), ENV);
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: x(11),
        addr: Addr::base(x(1)),
    });
    a.mov(x(0), 0);
    a.junk_ret(32);
    a.bind(refuse);
    a.mov(x(0), (-3i32) as u32 as u64);
    a.junk_ret(32);

    let stub = a.0.here() as u64;
    a.b(unexpected);

    a.bind(bad_env);
    a.exit(97);
    a.bind(pending);
    a.exit(98);
    a.bind(unexpected);
    a.exit(99);
    a.bind(bad_arg);
    a.exit(96);

    // _start
    a.bind(start);
    a.mov(x(19), DATA);
    a.mov(x(21), DATA + D_OUT);
    // Writes the byte in W9 and advances.
    let put = |a: &mut A| {
        a.ld_post(MemOp::Strb, x(9), x(21), 1);
    };
    // Calls the code at `addr`, or (`addr` < 0x1000) at the address the
    // data segment holds at that offset; X24 = 'X' if X25–X28 changed, else 0.
    let call = |a: &mut A, addr: u64| {
        for k in 25..=28u8 {
            a.mov(x(k), JUNK_HI | (k as u64) << 8);
        }
        if addr < 0x1000 {
            a.ld(MemOp::Ldr64, x(16), x(19), addr as u32);
        } else {
            a.mov(x(16), addr);
        }
        a.i(Inst::Blr { rn: x(16) });
        let (same, end) = (a.label(), a.label());
        for k in 25..=28u8 {
            a.mov(x(9), JUNK_HI | (k as u64) << 8);
            a.cmp(x(k), x(9));
            a.bc(Cond::Ne, end);
        }
        a.b(same);
        a.bind(end);
        a.mov(x(24), b'X' as u64);
        let skip = a.label();
        a.b(skip);
        a.bind(same);
        a.mov(x(24), 0);
        a.bind(skip);
    };
    // A check: 'P' if the flags say `cond`, else 'F'; 'X' wins.
    let verdict = |a: &mut A, cond: Cond| {
        a.mov(x(9), b'P' as u64);
        a.mov(x(10), b'F' as u64);
        a.i(Inst::CondSelect {
            op: cg_a64::CondSelOp::Csel,
            w: Width::X,
            rd: x(9),
            rn: x(9),
            rm: x(10),
            cond,
        });
        let keep = a.label();
        a.cbz(false, x(24), keep);
        a.mov_reg(x(9), x(24));
        a.bind(keep);
        put(a);
    };

    // JNI_OnLoad(vm, NULL) == JNI_VERSION_1_6
    a.mov(x(0), VM);
    a.mov(x(1), 0);
    call(&mut a, exports("JNI_OnLoad"));
    a.mov(x(11), 0x10006);
    a.orr(Width::W, x(0), Reg::ZR, x(0));
    a.cmp(x(0), x(11));
    verdict(&mut a, Cond::Eq);
    // Two natives registered.
    a.ld(MemOp::Ldr64, x(9), x(19), D_REGN as u32);
    a.cmp_imm(x(9), 2);
    verdict(&mut a, Cond::Eq);
    // loaded() == 1, the first native registered.
    a.mov(x(0), ENV);
    a.mov(x(1), CLS);
    call(&mut a, D_REG);
    a.and_imm(Width::X, x(0), x(0), 0xff);
    a.cmp_imm(x(0), 1);
    verdict(&mut a, Cond::Eq);

    // The cases: (string object, expect) pairs.
    a.mov(x(20), DATA + D_CASES);
    a.mov(x(22), cases.len() as u64);
    let (lp, fin) = (a.label(), a.label());
    a.cbz(false, x(22), fin);
    a.bind(lp);
    a.ld(MemOp::Ldr64, x(23), x(20), 0);
    a.mov(x(0), ENV);
    a.mov(x(1), CLS);
    a.mov_reg(x(2), x(23));
    call(&mut a, D_REG + 8);
    a.ld(MemOp::Ldr64, x(11), x(20), 8);
    let (throws, fail, pass, next) = (a.label(), a.label(), a.label(), a.label());
    a.cmp_imm(x(11), 2);
    a.bc(Cond::Eq, throws);
    // Same: a new, non-null string with equal units, nothing pending.
    a.cbz(false, x(0), fail);
    a.cmp(x(0), x(23));
    a.bc(Cond::Eq, fail);
    a.ld(MemOp::Ldr64, x(12), x(19), D_PENDING as u32);
    a.cbz(true, x(12), fail);
    a.ld(MemOp::Ldr32, x(12), x(0), 0);
    a.ld(MemOp::Ldr32, x(13), x(23), 0);
    a.cmp(x(12), x(13));
    a.bc(Cond::Ne, fail);
    a.add(x(14), x(0), 8);
    a.add(x(15), x(23), 8);
    let cmp_loop = a.label();
    a.bind(cmp_loop);
    a.cbz(false, x(12), pass);
    a.ld_post(MemOp::Ldrh, x(16), x(14), 2);
    a.ld_post(MemOp::Ldrh, x(17), x(15), 2);
    a.cmp(x(16), x(17));
    a.bc(Cond::Ne, fail);
    a.addsub(AddSub::Sub, false, x(12), x(12), 1);
    a.b(cmp_loop);
    // Throws: null, with ThrowNew's exception pending (then cleared).
    a.bind(throws);
    a.cbz(true, x(0), fail);
    a.ld(MemOp::Ldr64, x(12), x(19), D_PENDING as u32);
    a.cmp_imm(x(12), 2);
    a.bc(Cond::Ne, fail);
    a.i(Inst::Ldst {
        op: MemOp::Str64,
        rt: Reg::ZR,
        addr: Addr::Uimm {
            rn: x(19),
            off: D_PENDING as u32,
        },
    });
    a.b(pass);
    a.bind(fail);
    a.cmp_imm(x(19), 0); // never equal: 'F'
    verdict(&mut a, Cond::Eq);
    a.b(next);
    a.bind(pass);
    a.cmp(x(19), x(19)); // equal: 'P'
    verdict(&mut a, Cond::Eq);
    a.bind(next);
    a.add(x(20), x(20), 16);
    a.addsub(AddSub::Sub, true, x(22), x(22), 1);
    a.bc(Cond::Ne, lp);
    a.bind(fin);
    // "\n", write(1, out, n), exit_group(0)
    a.mov(x(9), b'\n' as u64);
    put(&mut a);
    a.mov(x(0), 1);
    a.mov(x(1), DATA + D_OUT);
    a.i(Inst::AddSubShifted {
        op: AddSub::Sub,
        s: false,
        w: Width::X,
        rd: x(2),
        rn: x(21),
        rm: x(1),
        shift: Shift::Lsl,
        amount: 0,
    });
    a.mov(x(8), 64);
    a.i(Inst::Svc { imm: 0 });
    a.exit(0);
    let code = a.0.finish().unwrap();

    // The data segment.
    let mut data = vec![0u8; D_CASES as usize];
    let put64 = |d: &mut Vec<u8>, at: u64, v: u64| {
        d[at as usize..at as usize + 8].copy_from_slice(&v.to_le_bytes())
    };
    put64(&mut data, D_ENV, DATA + D_ENV_TABLE);
    put64(&mut data, D_VM, DATA + D_VM_TABLE);
    for (k, name) in ENV_FNS.iter().enumerate() {
        let f = match *name {
            "GetStringLength" => get_length,
            "GetStringRegion" => get_region,
            "NewString" => new_string,
            "ExceptionCheck" => exception_check,
            "FindClass" => find_class,
            "ThrowNew" => throw_new,
            "EnsureLocalCapacity" => ensure_capacity,
            "GetMethodID" | "GetStaticMethodID" => get_method_id,
            "CallObjectMethodA" => call_object,
            "CallStaticObjectMethodA" => call_static_object,
            "ToReflectedMethod" => to_reflected,
            "IsSameObject" => is_same,
            "IsInstanceOf" => is_instance,
            "IsAssignableFrom" => is_assignable,
            "NewGlobalRef" => new_global,
            "DeleteLocalRef" => delete_local,
            "RegisterNatives" => register,
            n if n.starts_with("reserved") => continue,
            _ => stub,
        };
        put64(&mut data, D_ENV_TABLE + 8 * k as u64, TEXT + 0x1000 + f);
    }
    assert!(D_ENV_TABLE + 8 * ENV_FNS.len() as u64 <= D_VM_TABLE);
    for (k, name) in VM_FNS.iter().enumerate() {
        let f = match *name {
            "GetEnv" => get_env,
            n if n.starts_with("reserved") => continue,
            _ => stub,
        };
        put64(&mut data, D_VM_TABLE + 8 * k as u64, TEXT + 0x1000 + f);
    }
    assert!(D_OUT + cases.len() as u64 + 4 <= D_CASES);
    // Case table, then the string objects.
    let objs = D_CASES + 16 * cases.len() as u64;
    data.resize(objs as usize, 0);
    for (k, (units, expect)) in cases.iter().enumerate() {
        let at = data.len() as u64;
        data.extend((units.len() as u32).to_le_bytes());
        data.extend([0u8; 4]);
        data.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        data.resize(data.len().next_multiple_of(8), 0);
        put64(&mut data, D_CASES + 16 * k as u64, DATA + at);
        let e = match expect {
            Expect::Same => 1,
            Expect::Throws => 2,
        };
        put64(&mut data, D_CASES + 16 * k as u64 + 8, e);
    }
    let arena = data.len() as u64;
    put64(&mut data, D_ARENA, DATA + arena);
    assert!(DATA + arena + ARENA < SO_BASE);

    elf(&code, &data, arena + ARENA, so)
}

/// The library's `PT_LOAD` headers: (flags, offset, vaddr, filesz, memsz).
fn so_loads(so: &[u8]) -> Vec<(u32, u64, u64, u64, u64)> {
    let u16_at = |at: usize| u16::from_le_bytes(so[at..at + 2].try_into().unwrap()) as usize;
    let u32_at = |at: usize| u32::from_le_bytes(so[at..at + 4].try_into().unwrap());
    let u64_at = |at: usize| u64::from_le_bytes(so[at..at + 8].try_into().unwrap());
    let (phoff, phnum) = (u64_at(32) as usize, u16_at(56));
    (0..phnum)
        .map(|i| phoff + 56 * i)
        .filter(|&h| u32_at(h) == 1)
        .map(|h| {
            (
                u32_at(h + 4),
                u64_at(h + 8),
                u64_at(h + 16),
                u64_at(h + 32),
                u64_at(h + 40),
            )
        })
        .collect()
}

/// An `ET_EXEC` with the code at `TEXT + 0x1000`, the data at `DATA`
/// (`data_mem` bytes in memory) and the library's segments at `SO_BASE`.
fn elf(code: &[u8], data: &[u8], data_mem: u64, so: &[u8]) -> Vec<u8> {
    let loads = so_loads(so);
    let phnum = 2 + loads.len();
    let code_off = 0x1000u64;
    let data_off = (code_off + code.len() as u64).next_multiple_of(0x1000);
    let so_off = (data_off + data.len() as u64).next_multiple_of(0x10000);
    let mut f = vec![0u8; so_off as usize];
    f.extend_from_slice(so);
    f[..4].copy_from_slice(b"\x7fELF");
    f[4] = 2; // ELFCLASS64
    f[5] = 1; // little-endian
    f[6] = 1; // EV_CURRENT
    let w16 = |f: &mut Vec<u8>, at: usize, v: u16| f[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let w32 = |f: &mut Vec<u8>, at: usize, v: u32| f[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let w64 = |f: &mut Vec<u8>, at: usize, v: u64| f[at..at + 8].copy_from_slice(&v.to_le_bytes());
    w16(&mut f, 16, 2); // ET_EXEC
    w16(&mut f, 18, 183); // EM_AARCH64
    w32(&mut f, 20, 1);
    w64(&mut f, 24, TEXT + code_off); // e_entry: the first instruction branches to _start
    w64(&mut f, 32, 64); // e_phoff
    w16(&mut f, 52, 64);
    w16(&mut f, 54, 56);
    w16(&mut f, 56, phnum as u16);
    let mut ph = |k: usize, flags: u32, off: u64, vaddr: u64, filesz: u64, memsz: u64| {
        let h = 64 + 56 * k;
        w32(&mut f, h, 1); // PT_LOAD
        w32(&mut f, h + 4, flags);
        w64(&mut f, h + 8, off);
        w64(&mut f, h + 16, vaddr);
        w64(&mut f, h + 24, vaddr);
        w64(&mut f, h + 32, filesz);
        w64(&mut f, h + 40, memsz);
        w64(&mut f, h + 48, 0x1000);
    };
    // The code segment also maps the headers (offset 0).
    ph(
        0,
        5,
        0,
        TEXT,
        code_off + code.len() as u64,
        code_off + code.len() as u64,
    );
    ph(1, 6, data_off, DATA, data.len() as u64, data_mem);
    for (k, (flags, off, vaddr, filesz, memsz)) in loads.iter().enumerate() {
        ph(
            2 + k,
            *flags,
            so_off + off,
            SO_BASE + vaddr,
            *filesz,
            *memsz,
        );
    }
    f[code_off as usize..code_off as usize + code.len()].copy_from_slice(code);
    f[data_off as usize..data_off as usize + data.len()].copy_from_slice(data);
    assert!(64 + 56 * phnum <= code_off as usize);
    f
}
