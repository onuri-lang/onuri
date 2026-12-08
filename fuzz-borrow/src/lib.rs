//! Borrow-checker soundness fuzzer (ideas round 1, idea 2): "the frontend accepts" and "the
//! interpreter faults" means a hole in the checker.
//!
//! [`generate`] writes a random candidate-A program over the borrow-relevant subset: local
//! and global `FixedVec`, `Vec`, `Map` and `FixedString`, arrays, views (`as_slice`,
//! `&a[i..j]`, `for` over a view, view parameters and results), holder resources with view
//! fields, resources whose destructors change globals, value scopes (block, `if` and `match`
//! values), temporaries (`&f(x)`), `&mut` parameters and reborrows, early exits, a task with
//! `await`, and re-entry through an `#[export]` from a foreign call (also as a C library).
//! Globals that own resources (`GD: FixedVec<D, 4>`, `GDM: FixedMap<u32, D, 4>`) are assigned
//! over whole, overwritten by element and changed by method while the destructor of `D` may
//! itself use them (#187).
//! Indexes, range bounds and `get(range)` arguments are sometimes calls that change the base
//! or a global (`&v[0u32..pushr(&mut v)]`), so the order of a view and a change inside one
//! expression is exercised too.
//!
//! [`run_source`] compiles a program and, when the frontend and the IR checker accept it,
//! runs it on the interpreter with the debug checks on (`Machine::enable_debug_checks`,
//! `interp::dbg`; the reference parameters come from the parser, `front::ref_params`) and the
//! loan tracker of RFC-0013 §11.4 (`Machine::enable_loan_tracker`, on the functions' marked
//! IR), under several inputs and re-entry schedules. A run that ends in a debug
//! check, a loan violation, a `use after free`, a read of uninitialized memory or an access
//! outside an object is a soundness finding ([`Verdict::Hole`]); [`minimize`] shrinks it while
//! it keeps failing the same way.
//!
//! The generator only knows the syntax; it does not try to write programs the checker
//! accepts. Most programs are rejected, and those are not looked at further.

pub mod model;
pub mod mutate;

use onuri_interp::Diag;
use onuri_interp::front::{Candidate, borrowck, compile_library, compile_with, ref_params};
use onuri_interp::interp::{DebugChecks, Ext, Host, Machine, Memory, Val};

/// A small deterministic PRNG (splitmix64): the crate has no dependencies (CONSTITUTION 2.1).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
    /// True with probability `pct` percent.
    pub fn pct(&mut self, pct: u64) -> bool {
        self.next_u64() % 100 < pct
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// Which parts of the language a generated program may use.
#[derive(Debug, Clone, Copy)]
pub struct GenCfg {
    /// Only what the frontend before PR #100 parsed: no global `Vec`/`Map`, no value scopes or
    /// temporaries, and every function body inside `critical` (globals needed it then).
    pub legacy: bool,
    /// An `async fn` task with `await`, polled from `main`.
    pub tasks: bool,
    /// An `#[export]` that a foreign call (`ext_call`) re-enters.
    pub exports: bool,
    /// Build as a C library (`front::compile_library`): extern calls inside `unsafe`.
    pub c_library: bool,
    /// Views made by value scopes (`{ …; v }`, `if`/`match` values). Turning them off steers a
    /// campaign away from the holes they already find.
    pub scope_views: bool,
    /// Global collections of resources (`GD`, `GDM`): whole-global assignment, element
    /// overwrite and methods on them, with a destructor that may use them (#187).
    pub res_globals: bool,
}

impl GenCfg {
    pub fn current() -> Self {
        GenCfg {
            legacy: false,
            tasks: true,
            exports: true,
            c_library: false,
            scope_views: true,
            res_globals: true,
        }
    }
    pub fn legacy() -> Self {
        GenCfg {
            legacy: true,
            tasks: false,
            exports: false,
            c_library: false,
            scope_views: true,
            res_globals: false,
        }
    }
}

/// A name in scope and what it is.
#[derive(Clone, Debug, PartialEq)]
enum K {
    /// `[u32; 4]`
    Arr,
    /// `FixedVec<u32, 4>` (a local, a global, or a `&`/`&mut` parameter)
    Fv,
    /// `Vec<u32>`
    Vec,
    /// `FixedString<8>`
    Fs,
    /// `Map<u32, u32>`
    Map,
    /// `&[u32]` / `&mut [u32]`
    View,
    /// `&str`
    Str,
    /// `H { d: &[u32], at: u32 }`
    Holder,
    /// `HM { d: &mut [u32], at: u32 }`
    HolderMut,
    /// `D { id: u32 }`, whose destructor `dd` may change globals
    Res,
    /// `u32`
    U32,
    /// `P { a: u32, b: u32 }`, plain data
    P,
}

#[derive(Clone, Debug)]
struct Var {
    name: String,
    k: K,
    /// Writable (`var`, `&mut`).
    m: bool,
}

/// A helper function's parameter kinds and result.
#[derive(Clone, Debug)]
struct Sig {
    name: String,
    params: Vec<(K, bool)>,
    ret: Ret,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ret {
    Unit,
    U32,
    View,
    ViewMut,
}

struct Gen<'r> {
    r: &'r mut Rng,
    /// A second stream for the resource-global statements (#187): drawing them from `r` would
    /// change every program the earlier campaigns and recorded seeds stand for.
    r2: Rng,
    cfg: GenCfg,
    lines: Vec<String>,
    ind: usize,
    fresh: usize,
    scopes: Vec<Vec<Var>>,
    sigs: Vec<Sig>,
    /// Inside a loop body: `break`/`continue` allowed.
    in_loop: usize,
    /// The current function returns `u32` (an early `return` needs a value).
    ret_u32: bool,
    /// The current function is the task body (`await` allowed at the top level).
    in_task: bool,
    depth: usize,
}

const GLOBALS: &[(&str, K)] = &[("G", K::Fv), ("GS", K::Fs), ("GV", K::Vec), ("GM", K::Map)];

impl<'r> Gen<'r> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.lines
            .push(format!("{}{}", "    ".repeat(self.ind), s.as_ref()));
    }
    fn name(&mut self, p: &str) -> String {
        self.fresh += 1;
        format!("{p}{}", self.fresh)
    }
    fn vars(&self) -> Vec<Var> {
        let mut v: Vec<Var> = self.scopes.iter().flatten().cloned().collect();
        for (g, k) in GLOBALS {
            if self.cfg.legacy && matches!(k, K::Vec | K::Map) {
                continue;
            }
            v.push(Var {
                name: g.to_string(),
                k: k.clone(),
                m: true,
            });
        }
        v
    }
    fn of(&mut self, k: K) -> Option<Var> {
        let vs: Vec<Var> = self.vars().into_iter().filter(|v| v.k == k).collect();
        if vs.is_empty() {
            None
        } else {
            Some(self.r.pick(&vs).clone())
        }
    }
    fn of_m(&mut self, k: K) -> Option<Var> {
        let vs: Vec<Var> = self
            .vars()
            .into_iter()
            .filter(|v| v.k == k && v.m)
            .collect();
        if vs.is_empty() {
            None
        } else {
            Some(self.r.pick(&vs).clone())
        }
    }
    fn bind(&mut self, name: &str, k: K, m: bool) {
        self.scopes.last_mut().unwrap().push(Var {
            name: name.to_string(),
            k,
            m,
        });
    }
    fn unbind(&mut self, name: &str) {
        for s in &mut self.scopes {
            s.retain(|v| v.name != name);
        }
    }
    fn lit(&mut self) -> String {
        format!("{}u32", self.r.below(10))
    }
    fn small(&mut self) -> String {
        format!("{}", self.r.below(4))
    }

    /// A `u32` used as an index, a range bound or a method argument: a literal or `len()`
    /// mostly, sometimes a call that changes `base` (`pushr(&mut v)`, `pushb(&mut f)`), a
    /// global (`bumpr()`) or anything (a helper), so the base's view is formed before the
    /// change and read after it.
    fn eff(&mut self, base: Option<&Var>) -> String {
        if !self.r.pct(35) {
            return self.small();
        }
        let base_m = base.filter(|b| b.m).cloned();
        let pick = self.r.below(6);
        match (pick, base_m) {
            (0 | 1, Some(b)) if b.k == K::Fv => format!("pushr(&mut {})", b.name),
            (0 | 1, Some(b)) if b.k == K::Fs => format!("pushb(&mut {})", b.name),
            (0 | 1, Some(b)) if b.k == K::Arr => format!("pusha(&mut {})", b.name),
            (2, _) => "bumpr()".into(),
            (3, _) => match self.of_m(K::Fv) {
                Some(v) => format!("pushr(&mut {})", v.name),
                None => "bumpr()".into(),
            },
            (4, _) => match self.of_m(K::Fs) {
                Some(v) => format!("pushb(&mut {})", v.name),
                None => "bumpr()".into(),
            },
            _ => {
                let ss: Vec<Sig> = self
                    .sigs
                    .iter()
                    .filter(|s| s.ret == Ret::U32)
                    .cloned()
                    .collect();
                if ss.is_empty() {
                    return "bumpr()".into();
                }
                let s = self.r.pick(&ss).clone();
                self.call(&s, 2).unwrap_or_else(|| "bumpr()".into())
            }
        }
    }

    /// An extern call, inside `unsafe` in a C library.
    fn ext(&self, call: &str, value: bool) -> String {
        if self.cfg.c_library {
            if value {
                format!("unsafe {{ {call} }}")
            } else {
                format!("unsafe {{ {call}; }}")
            }
        } else if value {
            call.to_string()
        } else {
            format!("{call};")
        }
    }

    /// A shared (`want_mut` false) or mutable view expression.
    fn view(&mut self, want_mut: bool, depth: usize) -> Option<String> {
        for _ in 0..6 {
            let scope = !self.cfg.legacy && self.cfg.scope_views && depth <= 1;
            let pick = self.r.below(if scope { 10 } else { 7 });
            let e = match pick {
                0 => {
                    let a = if want_mut {
                        self.of_m(K::Arr)
                    } else {
                        self.of(K::Arr)
                    }?;
                    let mu = if want_mut { "mut " } else { "" };
                    match self.r.below(4) {
                        0 => format!("&{mu}{}", a.name),
                        1 => format!("&{mu}{}[0..{}]", a.name, 1 + self.r.below(4)),
                        2 => {
                            let e = self.eff(Some(&a));
                            format!("&{mu}{}[0u32..{e}]", a.name)
                        }
                        _ => format!("&{mu}{}[1..{}]", a.name, 1 + self.r.below(4)),
                    }
                }
                1 => {
                    let v = if want_mut {
                        self.of_m(K::Fv)
                    } else {
                        self.of(K::Fv)
                    }?;
                    let m = if want_mut {
                        "as_mut_slice()"
                    } else {
                        "as_slice()"
                    };
                    let mu = if want_mut { "mut " } else { "" };
                    match self.r.below(5) {
                        0 => {
                            let e = self.eff(Some(&v));
                            format!("&{mu}{}[0u32..{e}]", v.name)
                        }
                        1 => {
                            let e = self.eff(Some(&v));
                            format!("&{mu}{}.{m}[0u32..{e}]", v.name)
                        }
                        2 if !self.cfg.legacy => {
                            let e = self.eff(Some(&v));
                            format!("&{mu}{{ {}.{m} }}[0u32..{e}]", v.name)
                        }
                        _ => format!("{}.{m}", v.name),
                    }
                }
                2 => {
                    let vs: Vec<Var> = self
                        .vars()
                        .into_iter()
                        .filter(|v| v.k == K::View && (v.m || !want_mut))
                        .collect();
                    if vs.is_empty() {
                        continue;
                    }
                    let v = self.r.pick(&vs).clone();
                    match (self.r.below(3), want_mut) {
                        (0, _) if self.r.pct(70) => v.name,
                        (0, false) => {
                            let e = self.eff(None);
                            format!("&{}[0u32..{e}]", v.name)
                        }
                        (0, true) => {
                            let e = self.eff(None);
                            format!("&mut {}[0u32..{e}]", v.name)
                        }
                        (1, false) => format!("&{}[0..{}.len()]", v.name, v.name),
                        (1, true) => format!("&mut {}[0..{}.len()]", v.name, v.name),
                        (_, false) => format!("&{}[1..{}.len()]", v.name, v.name),
                        (_, true) => format!("&mut {}[0..1]", v.name),
                    }
                }
                3 => {
                    let h = if want_mut {
                        self.of(K::HolderMut)
                    } else if self.r.pct(70) {
                        self.of(K::Holder)
                    } else {
                        self.of(K::HolderMut)
                    }?;
                    format!("{}.d", h.name)
                }
                4 if !want_mut => {
                    let inner = self.view(false, depth + 1)?;
                    format!("idv({inner})")
                }
                5 if !self.cfg.legacy => {
                    let v = self.of(K::Fv)?;
                    if want_mut {
                        let inner = self.view(true, depth + 1)?;
                        format!("selm({inner})")
                    } else {
                        format!("sel(&{})", v.name)
                    }
                }
                6 => {
                    // A helper that returns a view.
                    let want = if want_mut { Ret::ViewMut } else { Ret::View };
                    let ss: Vec<Sig> = self
                        .sigs
                        .iter()
                        .filter(|s| s.ret == want)
                        .cloned()
                        .collect();
                    if ss.is_empty() {
                        continue;
                    }
                    let s = self.r.pick(&ss).clone();
                    self.call(&s, depth + 1)?
                }
                7 => {
                    let c = self.cond(depth + 1);
                    let a = self.view(want_mut, depth + 1)?;
                    let b = self.view(want_mut, depth + 1)?;
                    format!("if {c} {{ {a} }} else {{ {b} }}")
                }
                8 => {
                    let k = self.lit();
                    let a = self.view(want_mut, depth + 1)?;
                    let b = self.view(want_mut, depth + 1)?;
                    format!("match GM.get(&{k}) {{ Some(_) => {a}, None => {b} }}")
                }
                9 => {
                    let a = self.view(want_mut, depth + 1)?;
                    let pre = match self.r.below(4) {
                        0 => format!("let d{} = D {{ id: 1 }};", self.fresh + 1),
                        1 => "bump();".to_string(),
                        2 => format!("let q{} = {};", self.fresh + 1, self.lit()),
                        _ => String::new(),
                    };
                    self.fresh += 1;
                    format!("{{ {pre} {a} }}")
                }
                _ => continue,
            };
            return Some(e);
        }
        None
    }

    fn str_view(&mut self) -> Option<String> {
        match self.r.below(3) {
            0 => {
                let s = self.of(K::Str)?;
                Some(s.name)
            }
            1 => Some(format!("\"{}\"", self.r.pick(&["ab", "xyz", "q"]))),
            _ => {
                let f = self.of(K::Fs)?;
                Some(format!("{}.as_str()", f.name))
            }
        }
    }

    fn cond(&mut self, depth: usize) -> String {
        let x = self.u32e(depth + 1);
        let op = self.r.pick(&["<", ">", "==", "!="]).to_string();
        let k = self.small();
        format!("{x} {op} {k}")
    }

    /// A `u32` expression.
    fn u32e(&mut self, depth: usize) -> String {
        if depth > 2 {
            return self.lit();
        }
        for _ in 0..6 {
            let e = match self.r.below(if self.cfg.legacy { 13 } else { 17 }) {
                0 => self.lit(),
                1 => {
                    let Some(v) = self.of(K::View) else { continue };
                    format!("{}.len()", v.name)
                }
                2 => {
                    let Some(v) = self.of(K::View) else { continue };
                    let e = self.eff(None);
                    format!("{}[{e}]", v.name)
                }
                3 => {
                    let Some(v) = self.of(K::Fv) else { continue };
                    if self.r.pct(50) {
                        format!("{}.len()", v.name)
                    } else {
                        let e = self.eff(Some(&v));
                        format!("{}[{e}]", v.name)
                    }
                }
                4 => {
                    if !self.cfg.legacy && self.r.pct(60) {
                        // Text `get(range)` whose bound changes the text's owner.
                        let Some(f) = self.of(K::Fs) else { continue };
                        let base = if self.r.pct(70) {
                            format!("{}.as_str()", f.name)
                        } else {
                            self.str_view()
                                .unwrap_or_else(|| format!("{}.as_str()", f.name))
                        };
                        // The owner is changed more often here: that is the point of the form.
                        let e = if f.m && self.r.pct(30) {
                            format!("pushb(&mut {})", f.name)
                        } else {
                            self.eff(Some(&f))
                        };
                        format!(
                            "(match {base}.get(0u32..{e}) {{ Some(t) => if t.byte_len() > 1 {{ t.as_bytes()[1] as u32 }} else {{ 0u32 }}, None => 0u32 }})"
                        )
                    } else {
                        let Some(v) = self.of(K::Arr) else { continue };
                        let e = self.eff(Some(&v));
                        format!("{}[{e}]", v.name)
                    }
                }
                5 => {
                    let Some(v) = self.of(K::Holder).or_else(|| self.of(K::HolderMut)) else {
                        continue;
                    };
                    if self.r.pct(50) {
                        format!("{}.d[{}]", v.name, self.small())
                    } else {
                        format!("{}.at", v.name)
                    }
                }
                6 => {
                    let Some(v) = self.of(K::U32) else { continue };
                    v.name
                }
                7 => {
                    let ss: Vec<Sig> = self
                        .sigs
                        .iter()
                        .filter(|s| s.ret == Ret::U32)
                        .cloned()
                        .collect();
                    if ss.is_empty() {
                        continue;
                    }
                    let s = self.r.pick(&ss).clone();
                    let Some(c) = self.call(&s, depth + 1) else {
                        continue;
                    };
                    c
                }
                8 => {
                    let Some(v) = self.view(false, depth + 1) else {
                        continue;
                    };
                    format!("rd({v}, {})", self.small())
                }
                9 => {
                    let Some(v) = self.of(K::Vec) else { continue };
                    if self.r.pct(50) {
                        format!("{}.len()", v.name)
                    } else {
                        format!("{}[{}]", v.name, self.small())
                    }
                }
                10 => {
                    let Some(s) = self.str_view() else { continue };
                    format!("{s}.byte_len()")
                }
                11 => {
                    let k = self.small();
                    self.ext(&format!("input({k}u32)"), true)
                }
                12 => {
                    let Some(v) = self.of(K::Res) else { continue };
                    format!("{}.id", v.name)
                }
                13 => {
                    let c = self.cond(depth + 1);
                    let a = self.u32e(depth + 1);
                    let b = self.u32e(depth + 1);
                    format!("(if {c} {{ {a} }} else {{ {b} }})")
                }
                14 => {
                    // Temporaries (RFC-0012 4.5).
                    match self.r.below(4) {
                        0 => format!("rp(&mkp({}))", self.lit()),
                        1 => format!("rdd(&mkd({}))", self.lit()),
                        2 => format!("rd(&[{}, 2, 3], {})", self.lit(), self.small()),
                        _ => {
                            let Some(v) = self.view(false, depth + 1) else {
                                continue;
                            };
                            format!("rd2(&mkd({}), {v})", self.lit())
                        }
                    }
                }
                15 => {
                    let Some(m) = self.of(K::Map) else { continue };
                    format!(
                        "(match {}.get(&{}) {{ Some(x) => x, None => 0u32 }})",
                        m.name,
                        self.lit()
                    )
                }
                _ => {
                    let Some(v) = self.of(K::P) else { continue };
                    format!("{}.a", v.name)
                }
            };
            return e;
        }
        self.lit()
    }

    /// A call to `s` with arguments of the right kinds; `None` if some argument cannot be made.
    fn call(&mut self, s: &Sig, depth: usize) -> Option<String> {
        let mut args = Vec::new();
        for (k, m) in &s.params {
            let a = match k {
                K::View => {
                    if *m {
                        self.view(true, depth + 1)?
                    } else if !self.cfg.legacy && self.r.pct(10) {
                        format!("&[{}, 5, 6]", self.lit())
                    } else {
                        self.view(false, depth + 1)?
                    }
                }
                K::Fv => {
                    let v = if *m { self.of_m(K::Fv) } else { self.of(K::Fv) }?;
                    format!("&{}{}", if *m { "mut " } else { "" }, v.name)
                }
                K::Holder => {
                    let v = if *m {
                        self.of_m(K::Holder)
                    } else {
                        self.of(K::Holder)
                    }?;
                    format!("&{}{}", if *m { "mut " } else { "" }, v.name)
                }
                K::U32 => self.u32e(depth + 1),
                K::Res => {
                    let v = self.of(K::Res)?;
                    format!("&{}", v.name)
                }
                _ => return None,
            };
            args.push(a);
        }
        Some(format!("{}({})", s.name, args.join(", ")))
    }

    fn block(&mut self, n: usize) {
        self.scopes.push(Vec::new());
        self.ind += 1;
        for _ in 0..n {
            self.stmt();
        }
        self.ind -= 1;
        self.scopes.pop();
    }

    /// A statement on a global collection of resources (#187): assigned over whole (the old
    /// value is dropped in place), overwritten by element, or changed by a method that drops
    /// or hands back elements, while `dd` may use the same global.
    fn res_global_stmt(&mut self) {
        let k = 1 + self.r2.below(6);
        let i = self.r2.below(3);
        let line = match self.r2.below(14) {
            0..=2 => "GD = FixedVec::new();".to_string(),
            3 => "GDM = FixedMap::new();".to_string(),
            4 => {
                // A local collection moved into the global.
                self.fresh += 1;
                let w = format!("gw{}", self.fresh);
                self.line(format!("var {w}: FixedVec<D, 4> = FixedVec::new();"));
                self.line(format!("let _ = {w}.push(D {{ id: {k}u32 }});"));
                format!("GD = {w};")
            }
            5 => format!("GD[{i}u32] = D {{ id: {k}u32 }};"),
            6 => "GD.clear();".to_string(),
            7 => "GD.truncate(1u32);".to_string(),
            8 => "let _ = GD.pop();".to_string(),
            9 => format!("let _ = GD.push(D {{ id: {k}u32 }});"),
            10 => "if GD.len() > 1u32 { GD.swap(0u32, 1u32); }".to_string(),
            11 => format!("let _ = GDM.insert({i}u32, D {{ id: {k}u32 }});"),
            12 => format!("let _ = GDM.remove(&{i}u32);"),
            _ => {
                let o = self.ext(&format!("output(GD[{i}u32].id)"), false);
                format!("if GD.len() > {i}u32 {{ {o} }}")
            }
        };
        self.line(line);
    }

    fn stmt(&mut self) {
        if self.cfg.res_globals && self.r2.pct(5) {
            self.res_global_stmt();
            return;
        }
        self.depth += 1;
        let deep = self.depth > 3;
        for _ in 0..8 {
            let w = self.r.below(100);
            let ok = match w {
                // Views and bindings.
                0..=11 => {
                    let m = self.r.pct(25);
                    let Some(v) = self.view(m, 0) else { continue };
                    let n = self.name("s");
                    self.line(format!("let {n} = {v};"));
                    self.bind(&n, K::View, m);
                    true
                }
                12..=15 => {
                    let n = self.name("a");
                    let k = self.lit();
                    self.line(format!("var {n} = [{k}; 4];"));
                    self.bind(&n, K::Arr, true);
                    true
                }
                16..=18 => {
                    let n = self.name("v");
                    self.line(format!("var {n}: FixedVec<u32, 4> = FixedVec::new();"));
                    let k = self.lit();
                    self.line(format!("let _ = {n}.push({k});"));
                    self.line(format!("let _ = {n}.push(2u32);"));
                    self.bind(&n, K::Fv, true);
                    true
                }
                19..=20 => {
                    let Some(v) = self.view(false, 0) else {
                        continue;
                    };
                    let n = self.name("h");
                    let at = self.lit();
                    let kw = if self.r.pct(50) { "var" } else { "let" };
                    self.line(format!("{kw} {n} = H {{ d: {v}, at: {at} }};"));
                    self.bind(&n, K::Holder, kw == "var");
                    true
                }
                21 => {
                    let Some(v) = self.view(true, 0) else {
                        continue;
                    };
                    let n = self.name("hm");
                    self.line(format!("var {n} = HM {{ d: {v}, at: 0 }};"));
                    self.bind(&n, K::HolderMut, true);
                    true
                }
                22..=24 => {
                    let n = self.name("d");
                    let k = self.lit();
                    if !self.cfg.legacy && self.r.pct(30) {
                        self.line(format!("let {n} = mkd({k});"));
                    } else {
                        self.line(format!("let {n} = D {{ id: {k} }};"));
                    }
                    self.bind(&n, K::Res, false);
                    true
                }
                25..=26 => {
                    let Some(d) = self.of(K::Res) else { continue };
                    if self.r.pct(50) {
                        self.line(format!("dd({});", d.name));
                    } else {
                        self.line(format!("let _ = {};", d.name));
                    }
                    self.unbind(&d.name);
                    true
                }
                27..=28 => {
                    let n = self.name("x");
                    let e = self.u32e(0);
                    let kw = if self.r.pct(30) { "var" } else { "let" };
                    self.line(format!("{kw} {n} = {e};"));
                    self.bind(&n, K::U32, kw == "var");
                    true
                }
                29 if !self.cfg.legacy => {
                    let n = self.name("w");
                    self.line(format!("var {n}: Vec<u32> = Vec::new();"));
                    self.line(format!("{n}.push(1u32);"));
                    self.bind(&n, K::Vec, true);
                    true
                }
                30 if !self.cfg.legacy => {
                    let n = self.name("m");
                    self.line(format!("var {n}: Map<u32, u32> = Map::new();"));
                    self.bind(&n, K::Map, true);
                    true
                }
                31 => {
                    let n = self.name("f");
                    self.line(format!("var {n}: FixedString<8> = FixedString::new();"));
                    self.line(format!("let _ = {n}.push_str(\"ab\");"));
                    self.bind(&n, K::Fs, true);
                    true
                }
                32 => {
                    let Some(s) = self.str_view() else { continue };
                    let n = self.name("t");
                    self.line(format!("let {n} = {s};"));
                    self.bind(&n, K::Str, false);
                    true
                }
                33 if !self.cfg.legacy => {
                    let n = self.name("p");
                    let k = self.lit();
                    self.line(format!("let {n} = mkp({k});"));
                    self.bind(&n, K::P, false);
                    true
                }
                // Reads.
                34..=45 => {
                    let e = self.u32e(0);
                    let o = self.ext(&format!("output({e})"), false);
                    self.line(o);
                    true
                }
                46..=49 => {
                    // A guarded read through a view: runs even when the view is stale.
                    let Some(v) = self.of(K::View) else { continue };
                    let i = self.small();
                    let o = self.ext(&format!("output({}[{i}])", v.name), false);
                    self.line(format!("if {}.len() > {i} {{ {o} }}", v.name));
                    true
                }
                50..=51 => {
                    let Some(v) = self.of(K::Holder).or_else(|| self.of(K::HolderMut)) else {
                        continue;
                    };
                    let i = self.small();
                    let o = self.ext(&format!("output({}.d[{i}])", v.name), false);
                    self.line(o);
                    true
                }
                // Changes.
                52..=63 => {
                    let line = match self.r.below(16) {
                        0 => "bump();".to_string(),
                        1 => "fill();".to_string(),
                        2 | 3 => {
                            let Some(v) = self.of_m(K::Fv) else { continue };
                            match self.r.below(5) {
                                0 => format!("{}.clear();", v.name),
                                1 => format!("let _ = {}.pop();", v.name),
                                2 => format!("{}.truncate(1);", v.name),
                                _ => format!("let _ = {}.push({});", v.name, self.lit()),
                            }
                        }
                        4 => {
                            let Some(v) = self.of_m(K::Vec) else { continue };
                            match self.r.below(5) {
                                0 => format!("{}.clear();", v.name),
                                1 => format!("let _ = {}.pop();", v.name),
                                2 => format!("{}.truncate(1);", v.name),
                                3 => format!("{}.insert(0, {});", v.name, self.lit()),
                                _ => format!("{}.push({});", v.name, self.lit()),
                            }
                        }
                        5 => {
                            let Some(a) = self.of_m(K::Arr) else { continue };
                            format!("{}[{}] = {};", a.name, self.small(), self.lit())
                        }
                        6 => {
                            let vs: Vec<Var> = self
                                .vars()
                                .into_iter()
                                .filter(|v| v.k == K::View && v.m)
                                .collect();
                            if vs.is_empty() {
                                continue;
                            }
                            let v = self.r.pick(&vs).clone();
                            format!("{}[{}] = {};", v.name, self.small(), self.lit())
                        }
                        7 => {
                            let Some(f) = self.of_m(K::Fs) else { continue };
                            if self.r.pct(50) {
                                format!("{}.clear();", f.name)
                            } else {
                                format!("let _ = {}.push_str(\"zz\");", f.name)
                            }
                        }
                        8 => {
                            let Some(m) = self.of_m(K::Map) else { continue };
                            if self.r.pct(60) {
                                format!(
                                    "let _ = {}.insert({}, {});",
                                    m.name,
                                    self.lit(),
                                    self.lit()
                                )
                            } else {
                                format!("let _ = {}.remove(&{});", m.name, self.lit())
                            }
                        }
                        9 => {
                            let Some(h) = self.of_m(K::Holder) else {
                                continue;
                            };
                            let k = self.r.below(3);
                            if k == 0 {
                                let Some(v) = self.view(false, 0) else {
                                    continue;
                                };
                                format!("{}.d = {v};", h.name)
                            } else if k == 1 {
                                // Copy the view of a holder of this scope's own array.
                                let (b, t) = (self.name("b"), self.name("t"));
                                let n = self.lit();
                                self.line(format!("var {b} = [{n}; 3];"));
                                self.line(format!("let {t} = H {{ d: &{b}, at: 0u32 }};"));
                                format!("{}.d = {t}.d;", h.name)
                            } else {
                                let Some(o) = self.of(K::Holder) else {
                                    continue;
                                };
                                format!("{}.d = {}.d;", h.name, o.name)
                            }
                        }
                        10 => {
                            let Some(h) = self.of(K::HolderMut) else {
                                continue;
                            };
                            format!("{}.d[{}] = {};", h.name, self.small(), self.lit())
                        }
                        11 => {
                            let Some(v) = self.of_m(K::U32) else { continue };
                            format!("{} = {};", v.name, self.u32e(0))
                        }
                        12 if self.cfg.exports => {
                            // #161: hand foreign code the callback `cbk` (it may call it
                            // during a later `ext_call`, as it may call the export).
                            if self.r.below(3) == 0 {
                                "unsafe { register(cbk); }".to_string()
                            } else {
                                self.ext("ext_call()", false)
                            }
                        }
                        _ => {
                            // A helper call as a statement.
                            let ss: Vec<Sig> = self
                                .sigs
                                .iter()
                                .filter(|s| s.ret == Ret::Unit)
                                .cloned()
                                .collect();
                            if ss.is_empty() {
                                continue;
                            }
                            let s = self.r.pick(&ss).clone();
                            let Some(c) = self.call(&s, 0) else { continue };
                            format!("{c};")
                        }
                    };
                    self.line(line);
                    true
                }
                // Control flow.
                64..=69 if !deep => {
                    let c = self.cond(0);
                    self.line(format!("if {c} {{"));
                    let n = 1 + self.r.below(3);
                    self.block(n);
                    if self.r.pct(50) {
                        self.line("} else {");
                        let n = 1 + self.r.below(2);
                        self.block(n);
                    }
                    self.line("}");
                    true
                }
                70..=74 if !deep => {
                    let m = self.r.pct(25);
                    let Some(v) = self.view(m, 0) else { continue };
                    let x = self.name("e");
                    self.line(format!("for {x} in {v} {{"));
                    self.scopes.push(Vec::new());
                    self.ind += 1;
                    self.in_loop += 1;
                    if m {
                        let k = self.lit();
                        self.line(format!("*{x} = {k};"));
                    } else {
                        let o = self.ext(&format!("output({x})"), false);
                        self.line(o);
                        self.bind(&x, K::U32, false);
                    }
                    let n = self.r.below(3);
                    for _ in 0..n {
                        self.stmt();
                    }
                    self.in_loop -= 1;
                    self.ind -= 1;
                    self.scopes.pop();
                    self.line("}");
                    true
                }
                75..=76 if !deep => {
                    let x = self.name("i");
                    let n = 1 + self.r.below(3);
                    self.line(format!("for {x} in 0..{n}u32 {{"));
                    self.in_loop += 1;
                    self.scopes.push(vec![Var {
                        name: x.clone(),
                        k: K::U32,
                        m: false,
                    }]);
                    self.ind += 1;
                    for _ in 0..1 + self.r.below(3) {
                        self.stmt();
                    }
                    self.ind -= 1;
                    self.scopes.pop();
                    self.in_loop -= 1;
                    self.line("}");
                    true
                }
                77..=78 if !deep => {
                    self.line("{");
                    let n = 1 + self.r.below(3);
                    self.block(n);
                    self.line("}");
                    true
                }
                79 if self.in_loop > 0 => {
                    let c = self.cond(0);
                    let kw = if self.r.pct(50) { "break" } else { "continue" };
                    self.line(format!("if {c} {{ {kw}; }}"));
                    true
                }
                80 if !self.in_task && !self.cfg.legacy => {
                    let c = self.cond(0);
                    if self.ret_u32 {
                        let e = self.u32e(0);
                        self.line(format!("if {c} {{ return {e}; }}"));
                    } else {
                        self.line(format!("if {c} {{ return; }}"));
                    }
                    true
                }
                81..=82 if self.in_task && self.depth == 1 => {
                    let n = self.name("y");
                    let k = self.lit();
                    self.line(format!("let {n} = await leaf({k});"));
                    self.bind(&n, K::U32, false);
                    true
                }
                83..=85 if !self.cfg.legacy && self.cfg.scope_views => {
                    // A value scope that gives a view.
                    let Some(v) = self.view(false, 0) else {
                        continue;
                    };
                    let n = self.name("s");
                    let pre = match self.r.below(3) {
                        0 => format!("let d{} = D {{ id: 2 }};", self.fresh),
                        1 => "bump();".to_string(),
                        _ => format!("let _ = {};", self.u32e(1)),
                    };
                    self.line(format!("let {n} = {{ {pre} {v} }};"));
                    self.bind(&n, K::View, false);
                    true
                }
                86..=87 => {
                    // Reborrow a mutable view through a helper and keep using it.
                    let Some(v) = self.view(true, 0) else {
                        continue;
                    };
                    let n = self.name("s");
                    self.line(format!("let {n} = {v};"));
                    self.line(format!("wr(&mut {n}[0..{n}.len()]);"));
                    self.bind(&n, K::View, true);
                    true
                }
                88..=89 => {
                    let Some(v) = self.view(false, 0) else {
                        continue;
                    };
                    let ss: Vec<Sig> = self
                        .sigs
                        .iter()
                        .filter(|s| s.ret == Ret::U32)
                        .cloned()
                        .collect();
                    let f = if ss.is_empty() {
                        "bumpr()".to_string()
                    } else {
                        let s = self.r.pick(&ss).clone();
                        let Some(c) = self.call(&s, 1) else { continue };
                        c
                    };
                    // Argument order: the view is formed before the call runs.
                    let o = self.ext(&format!("output(rd2v({v}, {f}))"), false);
                    self.line(o);
                    true
                }
                _ => continue,
            };
            if ok {
                break;
            }
        }
        self.depth -= 1;
    }

    /// A helper's signature and body.
    fn helper(&mut self, k: usize) {
        let name = format!("f{k}");
        let shape = self.r.below(9);
        let (params, ret): (Vec<(&str, K, bool)>, Ret) = match shape {
            0 => (vec![("s", K::View, false)], Ret::U32),
            1 => (vec![("s", K::View, true)], Ret::Unit),
            2 => (vec![("s", K::View, false), ("n", K::U32, false)], Ret::View),
            3 => (vec![("v", K::Fv, false)], Ret::U32),
            4 => (vec![("v", K::Fv, true)], Ret::Unit),
            5 => (vec![("h", K::Holder, false)], Ret::U32),
            6 => (vec![("o", K::Holder, true)], Ret::Unit),
            7 => (vec![("x", K::U32, false)], Ret::U32),
            _ => (vec![("s", K::View, true)], Ret::ViewMut),
        };
        let ptxt: Vec<String> = params
            .iter()
            .map(|(n, k, m)| {
                let mu = if *m { "mut " } else { "" };
                match k {
                    K::View => format!("{n}: &{mu}[u32]"),
                    K::Fv => format!("{n}: &{mu}FixedVec<u32, 4>"),
                    K::Holder => format!("{n}: &{mu}H"),
                    _ => format!("{n}: u32"),
                }
            })
            .collect();
        let rtxt = match ret {
            Ret::Unit => String::new(),
            Ret::U32 => " -> u32".into(),
            Ret::View => " -> &[u32]".into(),
            Ret::ViewMut => " -> &mut [u32]".into(),
        };
        self.line(format!("fn {name}({}){rtxt} {{", ptxt.join(", ")));
        self.ind += 1;
        if self.cfg.legacy {
            self.line("critical {");
            self.ind += 1;
        }
        self.scopes = vec![
            params
                .iter()
                .map(|(n, k, m)| Var {
                    name: n.to_string(),
                    // A `&mut FixedVec` parameter is a place one can change through.
                    k: k.clone(),
                    m: *m,
                })
                .collect(),
        ];
        self.ret_u32 = ret == Ret::U32;
        let n = self.r.below(4);
        for _ in 0..n {
            self.stmt();
        }
        if shape == 6 {
            // A function that takes `&mut H` stores a view into it.
            match self.r.below(3) {
                0 => {
                    if let Some(v) = self.view(false, 0) {
                        self.line(format!("o.d = {v};"));
                    }
                }
                1 => {
                    let (b, t) = (self.name("b"), self.name("t"));
                    let k = self.lit();
                    self.line(format!("var {b} = [{k}; 3];"));
                    self.line(format!("let {t} = H {{ d: &{b}, at: 0u32 }};"));
                    self.line(format!("o.d = {t}.d;"));
                }
                _ => self.line("o.at = o.d.len();"),
            }
        }
        if self.cfg.legacy {
            self.ind -= 1;
            self.line("}");
        }
        match ret {
            Ret::Unit => {}
            Ret::U32 => {
                let e = self.u32e(0);
                self.line(format!("return {e};"));
            }
            Ret::View => {
                let e = self
                    .r
                    .pick(&["s", "&s[0..s.len()]", "&s[1..s.len()]"])
                    .to_string();
                self.line(format!("return {e};"));
            }
            Ret::ViewMut => {
                let e = self
                    .r
                    .pick(&["&mut s[1..s.len()]", "&mut s[0..s.len()]", "&mut s[0..1]"])
                    .to_string();
                self.line(format!("return {e};"));
            }
        }
        self.ind -= 1;
        self.line("}");
        self.sigs.push(Sig {
            name,
            params: params.iter().map(|(_, k, m)| (k.clone(), *m)).collect(),
            ret,
        });
    }

    fn body_fn(&mut self, head: &str, n: usize, task: bool) {
        self.line(head);
        self.ind += 1;
        if self.cfg.legacy {
            self.line("critical {");
            self.ind += 1;
        }
        self.scopes = vec![Vec::new()];
        self.ret_u32 = false;
        self.in_task = task;
        if head.contains("fn main") {
            self.line("fill();");
        }
        for _ in 0..n {
            self.stmt();
        }
        self.in_task = false;
        if self.cfg.legacy {
            self.ind -= 1;
            self.line("}");
        }
        self.ind -= 1;
        self.line("}");
    }
}

/// A random program for `seed`.
pub fn generate(seed: u64, cfg: GenCfg) -> String {
    let mut r = Rng::new(seed);
    // Mix the program shape a little per seed.
    let mut cfg = cfg;
    cfg.tasks &= r.pct(25);
    cfg.exports &= r.pct(35);
    cfg.c_library = cfg.exports && cfg.c_library && r.pct(50);
    let mut g = Gen {
        r: &mut r,
        r2: Rng::new(seed ^ 0x0187_0187_0187_0187),
        cfg,
        lines: Vec::new(),
        ind: 0,
        fresh: 0,
        scopes: vec![Vec::new()],
        sigs: Vec::new(),
        in_loop: 0,
        ret_u32: false,
        in_task: false,
        depth: 0,
    };
    let crit = |s: &str| {
        if cfg.legacy {
            format!("critical {{ {s} }}")
        } else {
            s.to_string()
        }
    };
    g.line("extern fn output(v: u32);");
    g.line("extern fn input(i: u32) -> u32;");
    if cfg.exports {
        g.line("extern fn ext_call();");
        g.line("extern fn register(f: unsafe fn());");
    }
    g.line("global var G: FixedVec<u32, 4> = FixedVec::new();");
    g.line("global var GS: FixedString<8> = FixedString::new();");
    if !cfg.legacy {
        g.line("global var GV: Vec<u32> = Vec::new();");
        g.line("global var GM: Map<u32, u32> = Map::new();");
    }
    if cfg.tasks {
        g.line("global var TICK: u32 = 0;");
    }
    if cfg.res_globals {
        g.line("global var TOUCH: u32 = 0;");
        g.line("global var GD: FixedVec<D, 4> = FixedVec::new();");
        g.line("global var GDM: FixedMap<u32, D, 4> = FixedMap::new();");
    }
    g.line("resource struct H { d: &[u32], at: u32 }");
    g.line("resource struct HM { d: &mut [u32], at: u32 }");
    g.line("#[drop(dd)] resource struct D { id: u32 }");
    if !cfg.legacy {
        g.line("struct P { a: u32, b: u32 }");
    }
    // The destructor: what it changes decides which borrows a drop ends.
    let dtor = {
        let mut opts = vec![
            String::new(),
            "bump();".into(),
            "G.clear();".into(),
            "let _ = G.push(d.id);".into(),
            "GS.clear();".into(),
        ];
        if !cfg.legacy {
            opts.push("GV.clear();".into());
            opts.push("let _ = GM.remove(&1u32);".into());
        }
        if cfg.exports {
            opts.push(g.ext("ext_call()", false));
        }
        g.r.pick(&opts).clone()
    };
    // #187: in some programs the destructor also uses the globals that own `D`s.
    let dtor = if cfg.res_globals && g.r2.pct(35) {
        let more = [
            "if d.id == 1u32 { GD.clear(); }",
            "GD.clear();",
            "let _ = GD.pop();",
            "if d.id < 3u32 { let _ = GD.push(D { id: d.id + 10u32 }); }",
            "if GD.len() > 0u32 { TOUCH = GD[0u32].id; }",
            "let _ = GDM.remove(&1u32);",
            "if d.id == 1u32 { GD.truncate(1u32); }",
        ];
        format!("{dtor} {}", g.r2.pick(&more))
    } else {
        dtor
    };
    g.line(format!("fn dd(d: D) {{ {} }}", crit(&dtor)));
    if cfg.exports {
        // A callback foreign code may get (`register`) and call during `ext_call` (#161).
        let opts = [
            "G.clear();",
            "let _ = G.push(7u32);",
            "GS.clear();",
            "bump();",
        ];
        let mut o: Vec<String> = opts.iter().map(|x| x.to_string()).collect();
        if !cfg.legacy {
            o.push("GV.clear();".into());
            o.push("let _ = GM.remove(&1u32);".into());
        }
        let body = g.r.pick(&o).clone();
        g.line(format!("fn cbk() {{ {} }}", crit(&body)));
    }
    g.line(format!(
        "fn bump() {{ {} }}",
        crit("G.clear(); let _ = G.push(9u32); GS.clear(); let _ = GS.push_str(\"z\");")
    ));
    if cfg.legacy {
        g.line("fn bumpr() -> u32 { critical { G.clear(); let _ = G.push(9u32); } return 3u32; }");
    } else {
        g.line("fn bumpr() -> u32 { G.clear(); let _ = G.push(9u32); GV.clear(); return 3u32; }");
    }
    let fill = if cfg.legacy {
        "G.clear(); let _ = G.push(1u32); let _ = G.push(2u32); let _ = G.push(3u32); let _ = G.push(4u32); GS.clear(); let _ = GS.push_str(\"abcd\");".to_string()
    } else {
        "G.clear(); let _ = G.push(1u32); let _ = G.push(2u32); let _ = G.push(3u32); let _ = G.push(4u32); GS.clear(); let _ = GS.push_str(\"abcd\"); GV.clear(); GV.push(5u32); GV.push(6u32); let _ = GM.insert(1u32, 7u32);".to_string()
    };
    let fill = if cfg.res_globals {
        format!(
            "{fill} if GD.len() < 3u32 {{ let _ = GD.push(D {{ id: 1u32 }}); let _ = GD.push(D {{ id: 2u32 }}); }} if GDM.len() < 2u32 {{ let _ = GDM.insert(1u32, D {{ id: 3u32 }}); let _ = GDM.insert(2u32, D {{ id: 4u32 }}); }}"
        )
    } else {
        fill
    };
    g.line(format!("fn fill() {{ {} }}", crit(&fill)));
    g.line("fn idv(s: &[u32]) -> &[u32] { return s; }");
    g.line("fn pushr(v: &mut FixedVec<u32, 4>) -> u32 { v.clear(); let _ = v.push(7u32); return 2u32; }");
    g.line("fn pushb(b: &mut FixedString<8>) -> u32 { b.clear(); let _ = b.push_str(\"z\"); return 2u32; }");
    g.line("fn pusha(a: &mut [u32; 4]) -> u32 { a[1] = 5u32; return 2u32; }");
    g.line("fn rd(s: &[u32], i: u32) -> u32 { return s[i]; }");
    g.line("fn rd2v(s: &[u32], i: u32) -> u32 { if s.len() > i { return s[i]; } return 0u32; }");
    g.line("fn wr(s: &mut [u32]) { if s.len() > 0 { s[0] = 8u32; } }");
    g.line("fn sel(v: &FixedVec<u32, 4>) -> &[u32] { return v.as_slice(); }");
    g.line("fn selm(s: &mut [u32]) -> &mut [u32] { return &mut s[0..s.len()]; }");
    if !cfg.legacy {
        g.line("fn mkp(x: u32) -> P { return P { a: x, b: 1u32 }; }");
        g.line("fn rp(p: &P) -> u32 { return p.a; }");
        g.line("fn mkd(x: u32) -> D { return D { id: x }; }");
        g.line("fn rdd(d: &D) -> u32 { return d.id; }");
        g.line("fn rd2(d: &D, s: &[u32]) -> u32 { if s.len() > 0 { return s[0] + d.id; } return d.id; }");
    }
    if cfg.tasks {
        g.line("fn leaf(w: Waker, k: u32) -> Option<u32> { if TICK > 0 { TICK = 0; return Some(k); } TICK = 1; return None; }");
    }
    let nh = g.r.below(4);
    for k in 0..nh {
        g.helper(k);
    }
    if cfg.exports {
        let n = 1 + g.r.below(3);
        g.body_fn("#[export(\"ex\")] pub fn ex() {", n, false);
    }
    if cfg.tasks {
        let n = 2 + g.r.below(4);
        g.body_fn("#[tasks(1)] async fn task(x: u32) {", n, true);
    }
    // `main`: the body, with the task polled to its end somewhere in it.
    let n = 3 + g.r.below(8);
    g.line("#[entry] fn main() {");
    g.ind += 1;
    if cfg.exports && g.r.below(3) == 0 {
        // #161: foreign code gets the callback first; a later `ext_call` may call it.
        g.line("unsafe { register(cbk); }");
    }
    if cfg.legacy {
        g.line("critical {");
        g.ind += 1;
    }
    g.scopes = vec![Vec::new()];
    g.ret_u32 = false;
    g.line("fill();");
    let at = g.r.below(n + 1);
    for i in 0..=n {
        if cfg.tasks && i == at {
            g.line("task::start(0u32, 1u32);");
            g.line("while !task::poll(0u32, Waker { slot: 0u32, gen: 0u32 }) {");
            g.ind += 1;
            g.scopes.push(Vec::new());
            g.stmt();
            g.scopes.pop();
            g.ind -= 1;
            g.line("}");
        }
        if i < n {
            g.stmt();
        }
    }
    if cfg.legacy {
        g.ind -= 1;
        g.line("}");
    }
    g.ind -= 1;
    g.line("}");
    let mut s = g.lines.join("\n");
    s.push('\n');
    if cfg.c_library {
        // Marks the program for `run_source`: build it as a C library.
        s.insert_str(0, "// c-library\n");
    }
    s
}

/// What a run of one program shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// The frontend (or the IR checker) rejects it.
    Rejected(String),
    /// Accepted; every run finished or stopped on a benign trap.
    Clean,
    /// Accepted, and a run faulted in a way no safe program can: a soundness hole.
    Hole {
        class: String,
        diag: String,
        run: String,
    },
    /// Accepted, and the interpreter failed in some other way (invalid IR, an internal error).
    Internal { diag: String, run: String },
}

/// The class of a fault: a soundness class, `None` for a benign stop, or `Some("internal: …")`.
fn classify(d: &Diag) -> Option<String> {
    let m = &d.msg;
    let hole = [
        "double drop",
        "lost drop",
        "dynamic loan violation",
        "stale read through a shared view",
        "stale read",
        "access outside the array",
        "use after scope end",
        "use after return",
        "alias of a unique borrow",
        "write through a shared view",
        "use after free",
        "load from uninitialized memory",
        "out-of-bounds memory access",
    ];
    for h in hole {
        if m.contains(h) {
            return Some(h.to_string());
        }
    }
    if d.kind == "trap" || m.contains("step budget") || m.starts_with("memory limit") {
        return None;
    }
    Some(format!("internal: {}", d.kind))
}

/// The fuzzer's host: `output`, `input(i)` from the run's input, and `ext_call`, which
/// re-enters the export `@ex` at the calls the schedule names.
struct FuzzHost {
    input: Vec<u32>,
    reenter_at: Option<usize>,
    /// The export foreign code re-enters: `@ex`, or a corpus program's `// reenter: @f`.
    reenter: String,
    ext_calls: usize,
    outputs: usize,
    /// The code address foreign code was handed with `register` (#161): a re-entry calls it
    /// instead of the export.
    registered: Option<u64>,
}

impl Host for FuzzHost {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        let u32v = |v: u64| Val::Int {
            v,
            signed: false,
            bits: 32,
        };
        match (name, args) {
            ("output", [_]) => {
                self.outputs += 1;
                Ok(Ext::Ret(Val::Unit))
            }
            ("input", [Val::Int { v, .. }]) => Ok(Ext::Ret(u32v(
                *self.input.get(*v as usize).unwrap_or(&0) as u64,
            ))),
            ("ext_call", []) => {
                let k = self.ext_calls;
                self.ext_calls += 1;
                Ok(match (self.reenter_at, self.registered) {
                    (Some(a), Some(addr)) if a == k || a == usize::MAX => Ext::Call {
                        addr,
                        args: Vec::new(),
                        ret: Val::Unit,
                    },
                    (Some(a), None) if a == k || a == usize::MAX => {
                        Ext::Reenter(self.reenter.clone())
                    }
                    _ => Ext::Ret(Val::Unit),
                })
            }
            // A table of callbacks handed to C (review of #162): kept by foreign code, nothing
            // to do here.
            ("give", [_]) => Ok(Ext::Ret(Val::Unit)),
            ("register", [Val::Int { v, .. }]) => {
                self.registered = Some(*v);
                Ok(Ext::Ret(Val::Unit))
            }
            _ => Err(format!("the fuzz host has no extern `{name}`")),
        }
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

/// The instruction budget of one run (generated loops are short; this only stops a runaway).
const STEPS: u64 = 200_000;

/// Compile `src` and, if it is accepted, run it with the debug checks under each input and
/// re-entry schedule. The first hole or internal failure is the verdict.
pub fn run_source(src: &str) -> Verdict {
    run_source_as(src)
}

/// [`run_source`] with the frontend's syntactic loan pass off (RFC-0013 §11.10, B F12), so a
/// program only the IR borrow check accepts can be run for its ground truth. Test use only.
pub fn run_source_without_old_checker(src: &str) -> Verdict {
    borrowck::test_only_without_old_checker(|| run_source_as(src))
}

/// [`run_source`] (or, with `old_off`, [`run_source_without_old_checker`]) on the program
/// compiled in RFC-0013 §11.4's physical test mode: every growth of a `Vec` reallocates and
/// frees the old buffer (`borrowck::test_only_tight_growth`), so a pointer kept into a buffer
/// across a growth is a use after free even where the normal capacity would have had room.
pub fn run_source_tight(src: &str, old_off: bool) -> Verdict {
    borrowck::test_only_tight_growth(|| {
        if old_off {
            run_source_without_old_checker(src)
        } else {
            run_source_as(src)
        }
    })
}

/// The ground truth for a program only the IR check accepts (RFC-0013 §10, §11.4): its run with
/// the loan pass off under the debug checks, and, when that is clean, the same with every
/// growth reallocating ([`run_source_tight`]).
pub fn ground_truth_without_old_checker(src: &str) -> Verdict {
    match run_source_without_old_checker(src) {
        Verdict::Clean => run_source_tight(src, true),
        v => v,
    }
}

thread_local! {
    /// Runs on this thread use only the physical debug checks ([`physical_checks_only`]).
    static PHYSICAL_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` with the loan tracker of RFC-0013 §11.4 off: its runs use only the physical debug
/// checks of #133 (dead slots past a length, freed frames, alias stamps on reference
/// parameters), as every run did before issue #175. For the tests that show what the tracker
/// adds, and to tell a tracker fault from a physical one.
pub fn physical_checks_only<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            PHYSICAL_ONLY.with(|p| p.set(self.0));
        }
    }
    let _r = Reset(PHYSICAL_ONLY.with(|p| p.replace(true)));
    f()
}

thread_local! {
    /// When set ([`record_drop_sites`]): the destructor entries under generated collection
    /// functions that the runs of this thread counted (`Machine::drop_sites`).
    static DROP_SITES: std::cell::RefCell<Option<std::collections::BTreeMap<String, u64>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` with every run of this thread counting where user destructors run inside generated
/// collection functions; gives the counts by stack of generated functions (ADR-0045).
pub fn record_drop_sites<T>(f: impl FnOnce() -> T) -> (T, std::collections::BTreeMap<String, u64>) {
    let old = DROP_SITES.with(|d| d.replace(Some(Default::default())));
    let r = f();
    let got = DROP_SITES.with(|d| d.replace(old)).unwrap_or_default();
    (r, got)
}

thread_local! {
    /// The functions that ran without their marked IR in the runs of this thread
    /// ([`take_untracked`]).
    static UNTRACKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The source functions that the runs of this thread since the last call ran as plain IR,
/// because their marked IR could not be lined up with the compiled function
/// (`borrowck::loan_funcs`, `LoanFuncs::untracked`), each once.
/// Also every function in which the tracker skipped a marker because its operand had no value
/// (`Machine::loan_markers_skipped`). The loan tracker sees no
/// `borrow.*` loan, no `move` and no scope end inside such a function, so a clean run of a
/// program that has one is **not** evidence that its loans are sound (review of #182): a
/// campaign counts these programs and reports an acceptance by the IR check alone among them
/// apart from the others. Runs under [`physical_checks_only`] record nothing.
pub fn take_untracked() -> Vec<String> {
    let mut v = UNTRACKED.with(|u| std::mem::take(&mut *u.borrow_mut()));
    v.sort();
    v.dedup();
    v
}

fn run_source_as(src: &str) -> Verdict {
    let lib = is_library(src);
    // The marked IR of the program's functions is what the loan tracker runs (§11.4).
    let (m, funcs) = borrowck::with_marked(|| {
        if lib {
            compile_library(src, Candidate::A)
        } else {
            compile_with(src, Candidate::A)
        }
    });
    let marked = match m {
        Ok(module) => borrowck::Marked { module, funcs },
        Err(d) => return Verdict::Rejected(format!("line {}: {}", d.line, d.msg)),
    };
    let checks = match ref_params(src) {
        Ok(c) => c,
        Err(d) => return Verdict::Rejected(format!("line {}: {}", d.line, d.msg)),
    };
    run_marked(&marked, checks, src)
}

/// Run a compiled program (its module and the marked IR of its functions) with the debug
/// checks `checks` and, unless [`physical_checks_only`] is in effect, the loan tracker.
/// `src` is only searched for `ext_call` and a `// reenter: @f` line.
pub fn run_marked(marked: &borrowck::Marked, checks: DebugChecks, src: &str) -> Verdict {
    let loans = (!PHYSICAL_ONLY.with(|p| p.get())).then(|| borrowck::loan_funcs(marked));
    if let Some(l) = &loans {
        UNTRACKED.with(|u| u.borrow_mut().extend(l.untracked.iter().cloned()));
    }
    let m = &marked.module;
    if let Err(e) = onuri_interp::check::check(m) {
        return Verdict::Rejected(format!("ir check: {}", e[0].msg));
    }
    let reenters = src.contains("ext_call");
    let reenter = src
        .lines()
        .find_map(|l| l.strip_prefix("// reenter: "))
        .and_then(|r| r.split_whitespace().next())
        .unwrap_or("@ex")
        .to_string();
    let mut runs: Vec<(Vec<u32>, Option<usize>)> =
        vec![(vec![0, 1, 2, 3], None), (vec![3, 0, 5, 1], None)];
    if reenters {
        runs.extend([
            (vec![0, 1, 2, 3], Some(0)),
            (vec![0, 1, 2, 3], Some(1)),
            (vec![0, 1, 2, 3], Some(usize::MAX)),
        ]);
    }
    for (input, reenter_at) in runs {
        let run = format!("input {input:?}, re-enter at {reenter_at:?}");
        let host = FuzzHost {
            input,
            reenter_at,
            reenter: reenter.clone(),
            ext_calls: 0,
            outputs: 0,
            registered: None,
        };
        let mut vm = match Machine::new(m, host) {
            Ok(vm) => vm,
            Err(d) => {
                return Verdict::Internal {
                    diag: d.to_json(),
                    run,
                };
            }
        };
        vm.step_limit = Some(STEPS);
        vm.depth_limit = Some(200);
        vm.enable_debug_checks(checks.clone());
        if let Some(l) = &loans {
            vm.enable_loan_tracker(l);
        }
        let sites = DROP_SITES.with(|d| d.borrow().is_some());
        if sites {
            vm.record_drop_sites();
        }
        let r = vm.run_entry();
        if sites {
            DROP_SITES.with(|d| {
                if let Some(all) = d.borrow_mut().as_mut() {
                    for (k, n) in vm.drop_sites() {
                        *all.entry(k).or_default() += n;
                    }
                }
            });
        }
        // A marker the tracker skipped is a loan it did not follow: counted with the
        // functions that ran untracked ([`take_untracked`]).
        UNTRACKED.with(|u| {
            u.borrow_mut()
                .extend(vm.loan_markers_skipped().iter().cloned())
        });
        if let Err(d) = r {
            match classify(&d) {
                None => {}
                Some(c) if c.starts_with("internal") => {
                    // A re-entry that recurses past the depth limit is a benign stop too.
                    if d.msg.contains("stack overflow") {
                        continue;
                    }
                    return Verdict::Internal {
                        diag: d.to_json(),
                        run,
                    };
                }
                Some(class) => {
                    return Verdict::Hole {
                        class,
                        diag: d.to_json(),
                        run,
                    };
                }
            }
        }
    }
    Verdict::Clean
}

/// Shrink `src` while `keep` holds, by removing and unwrapping lines and blocks (a block is a
/// line ending in `{` with the more-indented lines after it and its closing `}` line).
pub fn minimize(src: &str, keep: &dyn Fn(&str) -> bool) -> String {
    let mut lines: Vec<String> = src.lines().map(str::to_string).collect();
    let join = |ls: &[String]| {
        let mut s = ls.join("\n");
        s.push('\n');
        s
    };
    let ind = |l: &str| l.len() - l.trim_start().len();
    // The end (exclusive) of the unit starting at line `i`.
    let unit_end = |ls: &[String], i: usize| -> usize {
        let l = &ls[i];
        if !l.trim_end().ends_with('{') {
            return i + 1;
        }
        let d = ind(l);
        let mut j = i + 1;
        while j < ls.len() {
            let t = ls[j].trim_start();
            if ind(&ls[j]) == d && t.starts_with('}') && !t.ends_with('{') {
                return j + 1;
            }
            j += 1;
        }
        ls.len()
    };
    loop {
        let mut changed = false;
        // Chunks first (ddmin-style), then single units.
        let mut chunk = (lines.len() / 2).max(1);
        while chunk >= 1 {
            let mut i = 0;
            while i < lines.len() {
                let end = (i + chunk).min(lines.len());
                let mut cand = lines[..i].to_vec();
                cand.extend_from_slice(&lines[end..]);
                if cand.len() < lines.len() && keep(&join(&cand)) {
                    lines = cand;
                    changed = true;
                } else {
                    i += chunk;
                }
            }
            if chunk == 1 {
                break;
            }
            chunk /= 2;
        }
        let mut i = 0;
        while i < lines.len() {
            let end = unit_end(&lines, i);
            // Remove the whole unit.
            let mut cand = lines[..i].to_vec();
            cand.extend_from_slice(&lines[end..]);
            if keep(&join(&cand)) {
                lines = cand;
                changed = true;
                continue;
            }
            // Unwrap a block: keep its body (also only the first branch of an `if`/`else`).
            if end > i + 2 {
                let body: Vec<String> = lines[i + 1..end - 1]
                    .iter()
                    .take_while(|l| !(ind(l) == ind(&lines[i]) && l.trim_start().starts_with('}')))
                    .map(|l| l.strip_prefix("    ").unwrap_or(l).to_string())
                    .collect();
                let mut cand = lines[..i].to_vec();
                cand.extend(body);
                cand.extend_from_slice(&lines[end..]);
                if keep(&join(&cand)) {
                    lines = cand;
                    changed = true;
                    continue;
                }
            }
            i += 1;
        }
        if !changed {
            break;
        }
    }
    join(&lines)
}

/// A finding of a campaign: the seed, the program and what it did.
#[derive(Debug, Clone)]
pub struct Finding {
    pub seed: u64,
    pub src: String,
    pub verdict: Verdict,
}

/// Counts of one campaign.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub programs: u64,
    pub accepted: u64,
    pub holes: u64,
    pub internal: u64,
    /// Accepted programs with a function the loan tracker could not follow
    /// ([`take_untracked`]): their clean runs are not evidence about loans.
    pub untracked: u64,
}

/// Generate and run the programs of seeds `first..first + n`; return the counts and every
/// hole or internal failure (unminimized).
pub fn campaign(first: u64, n: u64, cfg: GenCfg) -> (Stats, Vec<Finding>) {
    let mut st = Stats::default();
    let mut found = Vec::new();
    for seed in first..first + n {
        let src = generate(seed, cfg);
        take_untracked();
        let v = run_source(&src);
        st.programs += 1;
        st.untracked += u64::from(!take_untracked().is_empty());
        match &v {
            Verdict::Rejected(_) => continue,
            Verdict::Clean => {}
            Verdict::Hole { .. } => st.holes += 1,
            Verdict::Internal { .. } => st.internal += 1,
        }
        st.accepted += 1;
        if !matches!(v, Verdict::Clean) {
            found.push(Finding {
                seed,
                src,
                verdict: v,
            });
        }
    }
    (st, found)
}

/// The predicate [`minimize`] keeps for a finding: still accepted, still the same class of
/// failure.
pub fn same_failure(v: &Verdict) -> impl Fn(&str) -> bool + use<> {
    let want = match v {
        Verdict::Hole { class, .. } => Some(class.clone()),
        Verdict::Internal { .. } => None,
        _ => panic!("not a failure"),
    };
    move |s: &str| match (run_source(s), &want) {
        (Verdict::Hole { class, .. }, Some(w)) => class == *w,
        (Verdict::Internal { .. }, None) => true,
        _ => false,
    }
}

/// Whether a corpus or generated program is built as a C library: the fuzzer's first-line
/// mark, or the adversarial corpus's `// lib`.
pub fn is_library(src: &str) -> bool {
    src.starts_with("// c-library") || src.contains("// lib")
}

/// How RFC-0013's IR borrow check (shadow mode, M1) compares with the frontend on one
/// program, with the run that decides whether a difference is a hole (§10).
#[derive(Debug, Clone)]
pub enum Shadow {
    /// Both accept.
    BothAccept,
    /// Both reject (the IR check on the IR lowered with the loan pass off).
    BothReject { old_rule: String, ir_rule: String },
    /// The frontend rejects, and it still rejects with its loan pass off (another rule, a type
    /// error): there is no IR to check.
    NotLowered { old_rule: String, off_rule: String },
    /// The frontend accepts and the IR check rejects; `run` is the program's run with the
    /// debug checks (a hole there is a frontend hole; a clean run an IR imprecision).
    OldAcceptsIrRejects {
        ir_rule: String,
        ir_msg: String,
        run: Verdict,
    },
    /// The frontend rejects and the IR check accepts; `run` is the run with the loan pass off
    /// (a hole there is an IR-check hole).
    OldRejectsIrAccepts { old_rule: String, run: Verdict },
}

/// The rule id of a frontend or IR-check diagnostic, else its kind and first words.
pub fn rule_of(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| {
            let w: Vec<&str> = d.msg.split_whitespace().take(6).collect();
            format!("{}: {}", d.kind, w.join(" "))
        })
}

/// Compare the frontend and the IR check on `src`, and run the differences.
pub fn shadow(src: &str) -> Shadow {
    compare(src, borrowck::shadow(src, Candidate::A, is_library(src)))
}

/// [`shadow`] for a package directory; differences are not run (the fuzz host runs one file).
pub fn shadow_dir(root: &std::path::Path) -> Shadow {
    compare("", borrowck::shadow_dir(root, Candidate::A))
}

fn compare(src: &str, sh: borrowck::Shadow) -> Shadow {
    let run = |f: fn(&str) -> Verdict| {
        if src.is_empty() {
            Verdict::Rejected("a package is not run".into())
        } else {
            f(src)
        }
    };
    let ir = sh.ir.as_ref();
    match (&sh.old, ir) {
        (Ok(()), Some(e)) if e.is_empty() => Shadow::BothAccept,
        (Ok(()), Some(e)) => Shadow::OldAcceptsIrRejects {
            ir_rule: rule_of(&e[0]),
            ir_msg: e[0].msg.clone(),
            run: run(run_source),
        },
        (Ok(()), None) => unreachable!("an accepted program is lowered"),
        (Err(d), None) => Shadow::NotLowered {
            old_rule: rule_of(d),
            off_rule: sh
                .old_off
                .as_ref()
                .and_then(|r| r.as_ref().err())
                .map_or(String::new(), rule_of),
        },
        (Err(d), Some(e)) if e.is_empty() => Shadow::OldRejectsIrAccepts {
            old_rule: rule_of(d),
            run: run(ground_truth_without_old_checker),
        },
        (Err(d), Some(e)) => Shadow::BothReject {
            old_rule: rule_of(d),
            ir_rule: rule_of(&e[0]),
        },
    }
}

/// RFC-0013 §14.4 item 13: whether the IR check differs on `src` from its first version's
/// pipeline (summaries by whole-program rounds, then a fresh analysis per function), which
/// must give the same errors. `None` when they agree or there is no IR to check.
pub fn reference_mismatch(src: &str) -> Option<String> {
    let sh = borrowck::shadow(src, Candidate::A, is_library(src));
    let (ir, mk) = (sh.ir?, sh.marked?);
    let fast: Vec<String> = ir.iter().map(Diag::to_json).collect();
    let slow: Vec<String> = onuri_interp::front::loans::reference_check(&mk)
        .iter()
        .map(Diag::to_json)
        .collect();
    (fast != slow).then(|| format!("check {fast:?}\nreference {slow:?}"))
}

/// Every `.onu` file under `root` (recursively), sorted; package directories (with a
/// `main.onu`) and IR files are left out: the IR check needs one source file's marked IR.
pub fn onu_files(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        if d.is_file() {
            out.push(d);
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        if d.join("main.onu").is_file() {
            out.push(d);
            continue;
        }
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "onu") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// One line of the shadow report: the class, the rules and the run.
pub fn shadow_line(s: &Shadow) -> (String, String) {
    let short = |v: &Verdict| match v {
        Verdict::Rejected(m) => format!("rejected({})", m.chars().take(60).collect::<String>()),
        Verdict::Clean => "clean".into(),
        Verdict::Hole { class, .. } => format!("HOLE({class})"),
        Verdict::Internal { diag, .. } => {
            format!("internal({})", diag.chars().take(60).collect::<String>())
        }
    };
    match s {
        Shadow::BothAccept => ("both-accept".into(), String::new()),
        Shadow::BothReject { old_rule, ir_rule } => {
            ("both-reject".into(), format!("{old_rule} | {ir_rule}"))
        }
        Shadow::NotLowered { old_rule, off_rule } => (
            "not-lowered".into(),
            if old_rule == off_rule {
                old_rule.clone()
            } else {
                format!("{old_rule} | off: {off_rule}")
            },
        ),
        Shadow::OldAcceptsIrRejects {
            ir_rule,
            ir_msg,
            run,
        } => (
            "old-accepts-new-rejects".into(),
            format!(
                "{ir_rule} | {} | {}",
                short(run),
                ir_msg.chars().take(200).collect::<String>()
            ),
        ),
        Shadow::OldRejectsIrAccepts { old_rule, run } => (
            "old-rejects-new-accepts".into(),
            format!("{old_rule} | {}", short(run)),
        ),
    }
}
