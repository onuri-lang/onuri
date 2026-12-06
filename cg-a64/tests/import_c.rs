//! RFC-0011 section 4.5 on `cg-a64`: `#[import(c = "lib.so")] extern fn name(…) -> T;`
//! becomes the IR attribute `import("lib", "sym")`, and `lower_so` binds it as RFC-0011
//! section 4.6 says: `DT_NEEDED` for the library, an undefined `.dynsym` entry, a PLT/GOT
//! call, no text relocation (ADR-0043). The library runs on `a64-sim` behind the simulator's
//! loader, with C callees that leave junk in every register they may (section 4.11, N2b),
//! and its results are compared with the interpreter's for the same program.
//!
//! Not run here: a real `ld.so`/bionic `linker64` binding the symbols of a real `libc.so`.
//! The file form is the one `android_so.rs` and `elf_so.rs` check for the NDK loader
//! (criterion 1d); the import path is the one L1 and L2 already use with their `needed`
//! libraries given by the caller.

use a64_sim::{Config, HostFns, Machine, mem};
use cg_a64::lower::{SoOptions, lower, lower_so, trap_kind};
use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_library, compile_with};
use onuri_interp::interp::{Ext, Host, Machine as Vm, Memory, Outcome, Val};
use onuri_interp::ir::Module;

mod so_check;
use so_check::*;

const LIB_BASE: u64 = 0x4000_0000;
const HOST_FNS: u64 = 0x6000_0000;
const LIMIT: u64 = 1_000_000;
/// What a C callee leaves above a 32-bit result and in the registers it may clobber.
const JUNK: u64 = 0x5a5a_a5a5_0000_0000;

const SRC: &str = r#"
#[import(c = "libc.so")]
extern fn getpid() -> i32;
#[import(c = "libmodel.so")]
extern fn twice(v: u32) -> u32;
#[import(c = "libmodel.so")]
extern fn minus(a: i32, b: i32) -> i32;
#[import(c = "libmodel.so")]
extern fn small(v: u32) -> u8;
#[import(c = "libmodel.so")]
extern fn flag(v: u32) -> bool;
#[import(c = "libmodel.so")]
extern fn wide(v: u64) -> u64;
#[import(c = "libmodel.so")]
extern fn note(v: u32);
#[import(c = "libunused.so")]
extern fn never(v: u32) -> u32;
// No attribute: bound from the libraries the builder lists, as before this step.
extern fn plain(v: u32) -> u32;

#[export("run")]
pub fn run(a: u32) -> u32 {
    // Invariant of every call here: the model's functions take and return exactly these C
    // types and keep no pointer (they get none).
    let p = unsafe { getpid() };
    if p != 4242 { return 0; }
    unsafe { note(a); }
    let t = unsafe { twice(a) };
    let q = unsafe { plain(a) };
    return t +% q;
}

#[export("diff")]
pub fn diff(a: i32, b: i32) -> i32 {
    return unsafe { minus(a, b) };
}

#[export("byte")]
pub fn byte(a: u32) -> u32 {
    let s = unsafe { small(a) };
    return s as u32;
}

#[export("truth")]
pub fn truth(a: u32) -> u32 {
    let f = unsafe { flag(a) };
    if f { return 1; }
    return 0;
}

#[export("word")]
pub fn word(a: u64) -> u64 {
    return unsafe { wide(a) };
}

fn unused() -> u32 {
    return unsafe { never(1) };
}
"#;

fn module(src: &str) -> Module {
    let m = compile_library(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    m
}

fn so(m: &Module, needed: &[&str]) -> Result<Vec<u8>, String> {
    lower_so(
        m,
        &SoOptions {
            soname: "libonuri_import.so".into(),
            needed: needed.iter().map(|s| s.to_string()).collect(),
        },
    )
    .map(|i| i.file)
}

/// The model library: one definition of what each C function returns, used by the stubs of
/// the simulator and by the interpreter's host. `Err` for a symbol it does not define.
fn model(name: &str, a: &[u64], notes: &mut Vec<u32>) -> Result<u64, String> {
    Ok(match name {
        "getpid" => 4242,
        "twice" => (a[0] as u32).wrapping_mul(2) as u64,
        "minus" => (a[0] as u32 as i32).wrapping_sub(a[1] as u32 as i32) as u32 as u64,
        "small" => a[0] & 0xff,
        "flag" => match a[0] as u32 {
            // A C function that breaks its declared `_Bool`: 2 is neither truth value.
            7 => 2,
            v => (v & 1) as u64,
        },
        "wide" => a[0] ^ 0xffff_0000_ffff_0000,
        "note" => {
            notes.push(a[0] as u32);
            0
        }
        "plain" => (a[0] as u32).wrapping_add(1) as u64,
        _ => return Err(format!("the model has no `{name}`")),
    })
}

/// (symbol, number of arguments, bits of the C result; 0 for `void`).
const SYMS: [(&str, usize, u32); 8] = [
    ("getpid", 0, 32),
    ("twice", 1, 32),
    ("minus", 2, 32),
    ("small", 1, 8),
    ("flag", 1, 8),
    ("wide", 1, 64),
    ("note", 1, 0),
    ("plain", 1, 32),
];

struct Sim {
    m: Machine,
    fns: HostFns,
    exports: Vec<(&'static str, u64)>,
    notes: Vec<u32>,
    /// The symbols the loader asked for, in order.
    resolved: Vec<String>,
}

fn sim(file: &[u8], without: Option<&str>) -> Result<Sim, String> {
    let mut m = Machine::new(Config::default());
    m.setup_stack(&[b"host"], &[], None).unwrap();
    let fns = m.map_host_fns(HOST_FNS, SYMS.len())?;
    let mut resolved = Vec::new();
    let mut resolve = |name: &str| {
        resolved.push(name.to_string());
        SYMS.iter()
            .position(|s| s.0 == name && Some(name) != without)
            .map(|i| fns.addr(i))
    };
    let lib = m.load_so(file, LIB_BASE, 4096, &mut resolve)?;
    let exports = ["run", "diff", "byte", "truth", "word", "both"]
        .into_iter()
        .filter_map(|n| lib.export(n).map(|a| (n, a)))
        .collect();
    Ok(Sim {
        m,
        fns,
        exports,
        notes: Vec::new(),
        resolved,
    })
}

impl Sim {
    /// Calls an export as a C caller; every import it calls is the model's function behind a
    /// stub that behaves as badly as the C ABI allows.
    fn call(&mut self, name: &str, args: &[u64]) -> Result<u64, String> {
        let addr = self.exports.iter().find(|e| e.0 == name).expect("export").1;
        let fns = self.fns;
        let notes = &mut self.notes;
        self.m
            .call(&fns, addr, args, LIMIT, &mut |m, i| {
                let (sym, n, bits) = SYMS[i];
                if !m.sp.is_multiple_of(16) {
                    return Err(format!(
                        "{sym} called with SP {:#x} not 16-byte aligned",
                        m.sp
                    ));
                }
                // A C callee reads only the bits of its parameter types: `int`s here, but
                // for `wide`'s 64-bit one.
                let a: Vec<u64> = (0..n)
                    .map(|k| {
                        if sym == "wide" {
                            m.x[k]
                        } else {
                            m.x[k] as u32 as u64
                        }
                    })
                    .collect();
                let r = model(sym, &a, notes)?;
                // Junk above a narrow result and for `void`; every other caller-saved
                // register clobbered.
                m.x[0] = match bits {
                    0 => JUNK | 0xdead,
                    64 => r,
                    b => JUNK | (r & ((1u64 << b) - 1)) | (0xab << b & 0xffff_ffff),
                };
                for (k, x) in m.x.iter_mut().enumerate().take(18).skip(1) {
                    *x = JUNK + k as u64;
                }
                for (k, v) in m
                    .vreg
                    .iter_mut()
                    .enumerate()
                    .filter(|(k, _)| !(8..16).contains(k))
                {
                    *v = JUNK | 0xf0 | k as u64;
                }
                Ok(())
            })
            .map_err(|e| e.to_string())
    }
}

/// The interpreter's stand-in for the libraries: the same model, by symbol.
#[derive(Default)]
struct ModelHost {
    notes: Vec<u32>,
}

impl Host for ModelHost {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        let a: Vec<u64> = args
            .iter()
            .map(|v| match v {
                Val::Int { v, .. } => Ok(*v),
                o => Err(format!("{name}: argument {o:?}")),
            })
            .collect::<Result<_, _>>()?;
        let r = model(name, &a, &mut self.notes)?;
        let int = |bits, signed| Val::Int { v: r, bits, signed };
        Ok(Ext::Ret(match name {
            "getpid" | "minus" => int(32, true),
            "small" => int(8, false),
            "flag" => Val::Bool(r == 1),
            "wide" => int(64, false),
            "note" => Val::Unit,
            _ => int(32, false),
        }))
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

fn interp(vm: &mut Vm<ModelHost>, name: &str, args: Vec<Val>) -> u64 {
    match vm.call_export(name, args) {
        Ok(Outcome::Returned(Val::Int { v, .. })) => v,
        o => panic!("{name}: {o:?}"),
    }
}

#[test]
fn an_import_names_its_library_in_the_file() {
    let m = module(SRC);
    let file = so(&m, &["libplain.so"]).unwrap();
    // The caller's list first, then each library an import that is called names, in
    // declaration order, once: `libmodel.so` has six imports and one entry; `libunused.so`
    // has none, because nothing reaches `never` (RFC-0011 4.5, "Unused imports").
    let p = check_so(
        &file,
        &["run", "diff", "byte", "truth", "word"],
        &["libplain.so", "libc.so", "libmodel.so"],
    );
    let undefined: Vec<&str> = p
        .syms
        .iter()
        .filter(|s| s.shndx == 0 && !s.name.is_empty())
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        undefined,
        [
            "getpid", "twice", "minus", "small", "flag", "wide", "note", "plain"
        ]
    );
    // A library the caller already lists is not listed twice.
    let again = so(&m, &["libmodel.so", "libplain.so"]).unwrap();
    check_so(
        &again,
        &["run", "diff", "byte", "truth", "word"],
        &["libmodel.so", "libplain.so", "libc.so"],
    );
    // The file depends on the program only: the same source gives the same bytes.
    assert_eq!(file, so(&module(SRC), &["libplain.so"]).unwrap());
    // A program without imports names no library of its own.
    let none = module("#[export(\"one\")]\npub fn one(a: u32) -> u32 { return a +% 1; }\n");
    check_so(&so(&none, &[]).unwrap(), &["one"], &[]);
}

#[test]
fn imports_run_as_aarch64_code_and_agree_with_the_interpreter() {
    let m = module(SRC);
    let file = so(&m, &["libplain.so"]).unwrap();
    let mut s = sim(&file, None).unwrap();
    // The loader bound exactly the symbols the file leaves undefined.
    let mut asked = s.resolved.clone();
    asked.sort();
    asked.dedup();
    let mut want: Vec<String> = SYMS.iter().map(|x| x.0.to_string()).collect();
    want.sort();
    assert_eq!(asked, want);

    let mut vm = Vm::new(&m, ModelHost::default()).unwrap();
    let u32v = |v: u32| Val::Int {
        v: v as u64,
        bits: 32,
        signed: false,
    };
    let i32v = |v: i32| Val::Int {
        v: v as u32 as u64,
        bits: 32,
        signed: true,
    };
    for a in [0u32, 1, 2, 41, 0x7fff_ffff, 0x8000_0000, u32::MAX] {
        // `run`: three imports with results and one without, in order.
        let native = s.call("run", &[JUNK | a as u64]).unwrap() as u32;
        assert_eq!(
            native,
            a.wrapping_mul(2).wrapping_add(a.wrapping_add(1)),
            "{a}"
        );
        assert_eq!(native as u64, interp(&mut vm, "run", vec![u32v(a)]), "{a}");
        // A `u8` result: the callee's junk above bit 7 is cut (N2b).
        let native = s.call("byte", &[a as u64]).unwrap() as u32;
        assert_eq!(native, a & 0xff, "{a}");
        assert_eq!(native as u64, interp(&mut vm, "byte", vec![u32v(a)]), "{a}");
        // A 64-bit result crosses whole.
        let w = (a as u64) << 32 | 0x1234;
        let native = s.call("word", &[w]).unwrap();
        assert_eq!(native, w ^ 0xffff_0000_ffff_0000);
        assert_eq!(
            native,
            interp(
                &mut vm,
                "word",
                vec![Val::Int {
                    v: w,
                    bits: 64,
                    signed: false
                }]
            )
        );
    }
    for (a, b) in [(5, 7), (i32::MIN, 1), (-1, i32::MAX), (0, 0)] {
        // Signed arguments and a signed result, with junk above both.
        let native = s
            .call("diff", &[JUNK | a as u32 as u64, JUNK | b as u32 as u64])
            .unwrap() as u32;
        assert_eq!(native as i32, a.wrapping_sub(b), "{a} {b}");
        assert_eq!(
            native as u64,
            interp(&mut vm, "diff", vec![i32v(a), i32v(b)]) & 0xffff_ffff,
            "{a} {b}"
        );
    }
    for a in [0u32, 1, 2, 3] {
        let native = s.call("truth", &[a as u64]).unwrap() as u32;
        assert_eq!(native, a & 1);
        assert_eq!(native as u64, interp(&mut vm, "truth", vec![u32v(a)]));
    }
    // The calls with no result happened once each, in the same order.
    assert_eq!(s.notes, vm.host.notes);
    assert_eq!(s.notes.len(), 7);

    // N2b: a C function that returns a `_Bool` of 2 stops the program at the call
    // (`boundary_bool`); the value never becomes an Onuri `bool`.
    let e = s.call("truth", &[7]).expect_err("boundary_bool");
    assert!(e.contains("SIGILL"), "{e}");
    let mut w = [0u8; 4];
    s.m.mem.read(s.m.pc, &mut w, mem::PROT_READ).unwrap();
    assert_eq!(trap_kind(u32::from_le_bytes(w)), Some("boundary_bool"));
}

#[test]
fn a_missing_symbol_fails_the_load() {
    // An import is bound when the library is loaded (`DF_BIND_NOW`): a library that does not
    // define it fails the load; it is not a null call later.
    let m = module(SRC);
    let file = so(&m, &["libplain.so"]).unwrap();
    for missing in ["getpid", "note", "plain"] {
        let e = match sim(&file, Some(missing)) {
            Ok(_) => panic!("loaded without `{missing}`"),
            Err(e) => e,
        };
        assert!(e.contains(missing), "{missing}: {e}");
    }
}

#[test]
fn only_a_shared_library_has_imports() {
    // A static executable has no loader to bind one: refused, also when nothing calls it
    // (the declarations are read from the module as written).
    for body in ["let _ = unsafe { getpid() }; return 1;", "return 1;"] {
        let src = format!(
            "#[import(c = \"libc.so\")]\nextern fn getpid() -> i32;\n#[entry]\nfn main() -> u32 {{ {body} }}\n"
        );
        let m = compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let e = lower(&m).expect_err("a static executable with an import");
        assert!(
            e.starts_with("{\"error\": \"unsupported_target\"") && e.contains("libc.so"),
            "{e}"
        );
    }
    // The `Map` seed is the runtime's own routine in a library too (ADR-0030): an IR module
    // that marks it as an import is refused, not bound to a library's `rand_seed`.
    let mut m = module(
        "extern fn rand_seed() -> u64;\n#[export(\"seed\")]\npub fn seed() -> u64 { return unsafe { rand_seed() }; }\n",
    );
    so(&m, &[]).unwrap();
    let e = m
        .externs
        .iter_mut()
        .find(|e| e.name == "@rand_seed")
        .unwrap();
    e.attrs.import = Some(("libc.so".into(), "rand_seed".into()));
    let e = so(&m, &[]).expect_err("an imported seed");
    assert!(e.contains("rand_seed"), "{e}");
    // The verifier's rules hold for a module built in memory as well: a path is no library.
    let mut m = module(SRC);
    m.externs[0].attrs.import = Some(("/data/local/tmp/evil.so".into(), "getpid".into()));
    let e = so(&m, &[]).expect_err("a path");
    assert!(e.contains("not a path"), "{e}");
}

/// A function and an imported extern of one name (spec section 4: separate tables, #168):
/// `call @twice` runs the module's function, `call_extern @twice` the library's, in a
/// library as in an executable. The module's `@twice` is not exported, so the file defines
/// no `twice` that could stand for the import.
#[test]
fn an_import_and_a_function_of_one_name_stay_apart() {
    let mut m = module(SRC);
    let extra = onuri_interp::parse::parse(
        "onuri.ir 0\nfn @twice(%v: u32) -> u32 {\n^entry:\n    %three = const u32 3\n    %r = mul.wrap %v, %three\n    ret %r\n}\nexport(\"both\")\nfn @both(%a: u32) -> u32 {\n^entry:\n    %mine = call @twice(%a)\n    %lib = call_extern @twice(%a)\n    %r = add.wrap %mine, %lib\n    ret %r\n}\n",
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    m.fns.extend(extra.fns);
    check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let file = so(&m, &["libplain.so"]).unwrap();
    let p = check_so(
        &file,
        &["run", "diff", "byte", "truth", "word", "both"],
        &["libplain.so", "libc.so", "libmodel.so"],
    );
    assert!(
        p.syms
            .iter()
            .filter(|s| s.name == "twice")
            .all(|s| s.shndx == 0),
        "the file defines a `twice`"
    );
    let mut s = sim(&file, None).unwrap();
    let mut vm = Vm::new(&m, ModelHost::default()).unwrap();
    for a in [0u32, 1, 7, 0x8000_0001, u32::MAX] {
        let native = s.call("both", &[a as u64]).unwrap() as u32;
        assert_eq!(native, a.wrapping_mul(5), "{a}");
        let v = Val::Int {
            v: a as u64,
            bits: 32,
            signed: false,
        };
        assert_eq!(native as u64, interp(&mut vm, "both", vec![v]), "{a}");
    }
}
