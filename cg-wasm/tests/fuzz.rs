//! Differential fuzzing of the structured lowering (from the review of
//! #129): random IR functions with up to 12 blocks, random block
//! parameters, `br`, `cond_br`, `switch` (sparse and dense), `ret` and
//! `trap`, and integer arithmetic of six types in both overflow modes in
//! between, each run on Node.js and on the interpreter with five inputs.
//! A global fuel counter ends every loop. Outputs, ends and trap kinds must
//! agree.
//!
//! `fuzz_cfg` runs 1,000 programs (5,000 cases) in every test run;
//! `fuzz_cfg_long` is `#[ignore]`d and runs `FUZZ_N` programs from seed
//! `FUZZ_SEED`: `FUZZ_N=50000 cargo test --release -p cg-wasm --test fuzz
//! -- --ignored --nocapture`. Prints `cg-wasm node fuzz: PASS`.

mod common;
#[path = "../../cg-x64/tests/corpus/mod.rs"]
mod corpus;

use std::collections::HashMap;
use std::fmt::Write as _;

use cg_wasm::lower::{Options, lower};
use corpus::{End, interp};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

#[derive(Clone, Copy)]
struct T {
    name: &'static str,
    signed: bool,
    bits: u32,
}
const TA: T = T {
    name: "u32",
    signed: false,
    bits: 32,
};
const TY: T = T {
    name: "i64",
    signed: true,
    bits: 64,
};
const TV: T = T {
    name: "u64",
    signed: false,
    bits: 64,
};
const TS: T = T {
    name: "i32",
    signed: true,
    bits: 32,
};
const TH: T = T {
    name: "i16",
    signed: true,
    bits: 16,
};
const TB: T = T {
    name: "u8",
    signed: false,
    bits: 8,
};
const TYPES: [T; 6] = [TA, TS, TY, TH, TB, TV];

fn lit(r: &mut Rng, t: T) -> i128 {
    let (lo, hi): (i128, i128) = if t.signed {
        (-(1i128 << (t.bits - 1)), (1i128 << (t.bits - 1)) - 1)
    } else {
        (0, (1i128 << t.bits) - 1)
    };
    match r.below(9) {
        0 => lo,
        1 => hi,
        2 => 0,
        3 => 1,
        4 => {
            if t.signed {
                -1
            } else {
                hi
            }
        }
        5 => (r.below(t.bits as u64 + 2)) as i128,
        6 => {
            if t.signed {
                lo + 1
            } else {
                hi - 1
            }
        }
        _ => {
            let span = (hi - lo + 1) as u128;
            lo + ((r.next() as u128 | ((r.next() as u128) << 64)) % span) as i128
        }
    }
}

struct G {
    r: Rng,
    s: String,
    n: usize,
}

impl G {
    fn fresh(&mut self) -> String {
        self.n += 1;
        format!("%v{}", self.n)
    }
    fn konst(&mut self, t: T) -> String {
        let k = lit(&mut self.r, t);
        let v = self.fresh();
        let _ = writeln!(self.s, "    {v} = const {} {k}", t.name);
        v
    }
    /// One random op updating cur[i].
    fn op(&mut self, cur: &mut [String; 6]) {
        let i = self.r.below(6) as usize;
        let t = TYPES[i];
        let a = cur[i].clone();
        let v = self.fresh();
        match self.r.below(10) {
            0..=5 => {
                let ops = [
                    "add", "sub", "mul", "div", "rem", "and", "or", "xor", "shl", "shr",
                ];
                let o = ops[self.r.below(ops.len() as u64) as usize];
                let b = if self.r.chance(50) {
                    self.konst(t)
                } else {
                    let j = (0..6)
                        .filter(|&j| TYPES[j].name == t.name)
                        .collect::<Vec<_>>();
                    cur[j[self.r.below(j.len() as u64) as usize]].clone()
                };
                let b = if (o == "shl" || o == "shr") && self.r.chance(80) {
                    let k = self.r.below(t.bits as u64);
                    let c = self.fresh();
                    let _ = writeln!(self.s, "    {c} = const {} {k}", t.name);
                    c
                } else if (o == "div" || o == "rem") && self.r.chance(70) {
                    // avoid zero divisor mostly: or with 1
                    let one = self.fresh();
                    let _ = writeln!(self.s, "    {one} = const {} 1", t.name);
                    let bb = self.fresh();
                    let _ = writeln!(self.s, "    {bb} = or {b}, {one}");
                    bb
                } else {
                    b
                };
                let suf = match o {
                    "add" | "sub" | "mul" | "div" | "rem" => {
                        if self.r.chance(15) {
                            ".trap"
                        } else {
                            ".wrap"
                        }
                    }
                    _ => "",
                };
                let _ = writeln!(self.s, "    {v} = {o}{suf} {a}, {b}");
            }
            6 => {
                let _ = writeln!(self.s, "    {v} = not {a}");
            }
            _ => {
                // conversion from another var
                let j = self.r.below(6) as usize;
                let s = TYPES[j];
                let src = cur[j].clone();
                if s.bits < t.bits {
                    let k = if self.r.chance(50) { "zext" } else { "sext" };
                    let _ = writeln!(self.s, "    {v} = {k}.{} {src}", t.name);
                } else if s.bits > t.bits {
                    let _ = writeln!(self.s, "    {v} = trunc.{} {src}", t.name);
                } else if s.name != t.name {
                    let _ = writeln!(self.s, "    {v} = zext.{} {src}", t.name);
                } else {
                    let _ = writeln!(self.s, "    {v} = xor {a}, {src}");
                }
            }
        }
        cur[i] = v;
    }
    fn out(&mut self, cur: &[String; 6]) {
        for (i, t) in TYPES.iter().enumerate() {
            if !self.r.chance(40) {
                continue;
            }
            let v = if t.bits == 64 {
                let v = self.fresh();
                let _ = writeln!(self.s, "    {v} = trunc.u32 {}", cur[i]);
                v
            } else if t.name == "u32" {
                cur[i].clone()
            } else {
                let v = self.fresh();
                let k = if t.bits < 32 && self.r.chance(50) {
                    "sext"
                } else {
                    "zext"
                };
                let _ = writeln!(self.s, "    {v} = {k}.u32 {}", cur[i]);
                v
            };
            let _ = writeln!(self.s, "    call_extern @output({v})");
        }
    }
    fn args(&mut self, cur: &[String; 6]) -> String {
        format!("({})", cur.join(", "))
    }
}

fn genp(seed: u64) -> String {
    let mut g = G {
        r: Rng(seed.wrapping_mul(0x9e3779b97f4a7c15) | 1),
        s: String::new(),
        n: 0,
    };
    for _ in 0..4 {
        g.r.next();
    }
    let nb = 2 + g.r.below(11) as usize;
    let fuel = 5 + g.r.below(60);
    let mut s = String::from(
        "onuri.ir 0\nextern fn @input_len() -> u32\nextern fn @input(u32) -> u32\nextern fn @output(u32) -> unit\nglobal @fuel: u32 = 0\n\nentry\nfn @main() -> unit {\n^entry:\n    %fp = global.addr @fuel\n    %zero = const u32 0\n    %one = const u32 1\n",
    );
    let _ = writeln!(s, "    %f0 = const u32 {fuel}\n    store %fp, %f0");
    let _ = writeln!(
        s,
        "    %a0 = call_extern @input(%zero)\n    %b0x = call_extern @input(%one)\n    %b0 = zext.i32 %b0x\n    %y0 = sext.i64 %a0\n    %z0 = trunc.i16 %b0x\n    %w0 = trunc.u8 %a0\n    %u0 = zext.u64 %b0x"
    );
    let _ = writeln!(
        s,
        "    br ^B{}(%a0, %b0, %y0, %z0, %w0, %u0)",
        g.r.below(nb as u64)
    );
    for k in 0..nb {
        let _ = writeln!(
            s,
            "^B{k}(%a{k}_: u32, %b{k}_: i32, %y{k}_: i64, %z{k}_: i16, %w{k}_: u8, %u{k}_: u64):\n    %fl{k} = load %fp\n    %fd{k} = sub.wrap %fl{k}, %one\n    store %fp, %fd{k}\n    %fz{k} = eq %fl{k}, %zero\n    cond_br %fz{k}, ^exit, ^C{k}\n^C{k}:"
        );
        let mut cur = [
            format!("%a{k}_"),
            format!("%b{k}_"),
            format!("%y{k}_"),
            format!("%z{k}_"),
            format!("%w{k}_"),
            format!("%u{k}_"),
        ];
        g.s.clear();
        let nops = g.r.below(7);
        for _ in 0..nops {
            g.op(&mut cur);
        }
        g.out(&cur);
        let tgt = |g: &mut G| g.r.below(nb as u64);
        match g.r.below(100) {
            0..=29 => {
                let j = tgt(&mut g);
                let a = g.args(&cur);
                let _ = writeln!(g.s, "    br ^B{j}{a}");
            }
            30..=64 => {
                let i = g.r.below(6) as usize;
                let kk = g.konst(TYPES[i]);
                let c = g.fresh();
                let cmps = ["eq", "ne", "lt", "le", "gt", "ge"];
                let cm = cmps[g.r.below(6) as usize];
                let _ = writeln!(g.s, "    {c} = {cm} {}, {kk}", cur[i]);
                let (j1, j2) = (tgt(&mut g), tgt(&mut g));
                let (a1, a2) = (g.args(&cur), g.args(&cur));
                let _ = writeln!(g.s, "    cond_br {c}, ^B{j1}{a1}, ^B{j2}{a2}");
            }
            65..=93 => {
                let i = g.r.below(6) as usize;
                let t = TYPES[i];
                let big = g.r.chance(20);
                let nc = 1 + g.r.below(if big { 40 } else { 6 });
                let mut keys = std::collections::BTreeSet::new();
                for _ in 0..nc {
                    let k = if g.r.chance(60) {
                        g.r.below(8) as i128
                    } else {
                        lit(&mut g.r, t)
                    };
                    let k = if !t.signed && k < 0 { 0 } else { k };
                    keys.insert(k);
                }
                let d = tgt(&mut g);
                let da = g.args(&cur);
                let mut line = format!("    switch {}, ^B{d}{da}", cur[i]);
                for k in keys {
                    let j = tgt(&mut g);
                    let a = g.args(&cur);
                    let _ = write!(line, ", {k}: ^B{j}{a}");
                }
                let _ = writeln!(g.s, "{line}");
            }
            94..=98 => {
                let _ = writeln!(g.s, "    ret");
            }
            _ => {
                let _ = writeln!(g.s, "    trap");
            }
        }
        s.push_str(&g.s);
    }
    s.push_str("^exit:\n    ret\n}\n");
    s
}

const RUNNER: &str = r#"
import {readFileSync} from "node:fs";
const man = JSON.parse(readFileSync(new URL("manifest.json", import.meta.url), "utf8"));
class HostError extends Error {}
const lines = [];
for (const p of man) {
  const bytes = readFileSync(new URL(p.file, import.meta.url));
  if (!WebAssembly.validate(bytes)) { lines.push(`R ${p.name}\t-1\tinvalid\t\t`); continue; }
  const mod = new WebAssembly.Module(bytes);
  p.cases.forEach((c, k) => {
    const out = [];
    const js = {
      input_len: () => c.length,
      input: i => { i >>>= 0; if (i >= c.length) throw new HostError(`input(${i})`); return c[i]; },
      output: v => { if (out.length >= 100000) throw new Error("output limit"); out.push(v >>> 0); },
    };
    let end = "ok", kind = "";
    try {
      new WebAssembly.Instance(mod, {js}).exports._start();
    } catch (e) {
      if (e instanceof HostError) end = "error";
      else if (e instanceof WebAssembly.RuntimeError) {
        end = "trap";
        const m = /wasm-function\[(\d+)\]/.exec(e.stack || "");
        kind = (m && p.traps[m[1]]) || ("not a trap stub: " + e.message);
      } else if (e instanceof RangeError && /call stack/i.test(e.message)) {
        end = "trap"; kind = "stack overflow";
      } else { end = "other"; kind = String(e).replace(/[\t\n]/g, " "); }
    }
    lines.push(`R ${p.name}\t${k}\t${end}\t${kind}\t${out.join(",")}`);
  });
}
console.log(lines.join("\n"));
console.log("DONE");
"#;

type Prog = (u64, onuri_interp::ir::Module, Vec<Vec<u32>>);

fn fuzz(n: u64, base: u64, name: &str) {
    let dir = common::work_dir(name);
    let mut man = String::from("[");
    let mut progs: Vec<Prog> = Vec::new();
    for seed in base..base + n {
        let src = genp(seed);
        let m = onuri_interp::parse::parse(&src)
            .unwrap_or_else(|d| panic!("parse {seed}: {}\n{src}", d.to_json()));
        let l = lower(&m, &Options::default())
            .unwrap_or_else(|d| panic!("seed {seed}: {}\n{src}", d.to_json()));
        std::fs::write(dir.join(format!("p{seed}.wasm")), &l.wasm).unwrap();
        let mut r = Rng(seed | 1);
        let mut cases = vec![vec![0u32, 0], vec![u32::MAX, 0x80]];
        for _ in 0..3 {
            let a = match r.below(4) {
                0 => r.below(10) as u32,
                1 => 0x8000_0000u32.wrapping_add(r.below(3) as u32),
                _ => r.next() as u32,
            };
            cases.push(vec![a, r.next() as u32]);
        }
        let traps: Vec<String> = l
            .traps
            .iter()
            .map(|(i, k)| format!("\"{i}\":{k:?}"))
            .collect();
        if !progs.is_empty() {
            man.push(',');
        }
        let cs: Vec<String> = cases
            .iter()
            .map(|c| format!("[{},{}]", c[0], c[1]))
            .collect();
        let _ = write!(
            man,
            "{{\"name\":\"{seed}\",\"file\":\"p{seed}.wasm\",\"cases\":[{}],\"traps\":{{{}}}}}",
            cs.join(","),
            traps.join(",")
        );
        progs.push((seed, m, cases));
    }
    man.push(']');
    std::fs::write(dir.join("manifest.json"), man).unwrap();
    std::fs::write(dir.join("run.mjs"), RUNNER).unwrap();
    let Some(out) = common::run(&dir, "run.mjs") else {
        common::skip("cg-wasm node fuzz");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    let mut got = HashMap::new();
    for line in out.lines().filter_map(|l| l.strip_prefix("R ")) {
        let f: Vec<&str> = line.split('\t').collect();
        got.insert(
            (f[0].to_string(), f[1].to_string()),
            (f[2].to_string(), f[3].to_string(), f[4].to_string()),
        );
    }
    let mut bad = Vec::new();
    let mut cases = 0;
    for (seed, m, cs) in &progs {
        for (k, c) in cs.iter().enumerate() {
            cases += 1;
            let (o, end, kind) = interp(m, c);
            let end = match end {
                End::Ok => "ok",
                End::Trap => "trap",
                End::Error => "error",
            };
            let kind = if end == "trap" { kind } else { "" };
            let o: Vec<String> = o.iter().map(|v| v.to_string()).collect();
            let want = (end.to_string(), kind.to_string(), o.join(","));
            let g = got.get(&(seed.to_string(), k.to_string()));
            if g != Some(&want) {
                bad.push(format!(
                    "seed {seed} case {c:?}: Node.js {g:?}, interpreter {want:?}"
                ));
                break;
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} mismatching:\n{}",
        bad.len(),
        bad.join("\n")
    );
    eprintln!("fuzz: {} programs, {cases} cases agree", progs.len());
    println!("cg-wasm node fuzz: PASS");
}

#[test]
fn fuzz_cfg() {
    fuzz(1000, 1, "fuzz");
}

#[test]
#[ignore]
fn fuzz_cfg_long() {
    let env = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(d)
    };
    fuzz(env("FUZZ_N", 10_000), env("FUZZ_SEED", 1), "fuzz_long");
}
