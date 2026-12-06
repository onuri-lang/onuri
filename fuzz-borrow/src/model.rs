//! Exhaustive small-scope validation of the generated collection functions against a
//! reference model (ADR-0045; issue #174).
//!
//! The std collections are generated IR (`front::colls`), trusted by RFC-0013 §7.2 rule 2 and
//! pinned by tests. This module is the test that pins them. For one collection type and one
//! element type it writes a *driver*: an Onuri program that reads commands from its host and
//! runs the public methods of two instances (`g`, the one under test, and `h`, a second one
//! of another length). A [`Case`] is a command tape. The same tape is run by the interpreter
//! (with the debug checks of `interp::dbg` on, so a fault the output does not show still
//! counts) and by a reference model written in Rust, and the two must agree on everything
//! the program prints: each method's result, the final contents of both collections, and
//! every destructor call in order. Each element carries an id, and a destructor prints its
//! id, so "each value is dropped exactly once, in the model's order" is part of the output.
//!
//! [`cases`] enumerates, for every length up to `n`: both ways of reaching the state (pushes
//! alone, and one push more followed by a `pop`, which leaves a stale slot past the length),
//! every method, every argument in range and one past it. A driver with locals runs each case
//! twice: with a final dump of both collections, and leaving them as they are to their drop
//! glue ([`LEAVE`]). A run that ends normally must leave no heap slot live. The heap kinds
//! also run in the tight growth mode, with an injected maximum capacity and under a heap
//! limit ([`Config`]), which is how the failure paths of `grow` and `Map.rebuild` are reached.
//!
//! **Re-entry.** A destructor may run inside a generated function (`truncate`, `clear`, drop
//! glue, a failed `try_push` or `try_insert`), and when the collection is a global it can
//! reach the collection that function is working on (RFC-0013 §7.2 rule 2; ADR-0023
//! decision 4). In a driver with global collections the destructor asks the host whether to
//! run commands, so a case can also say: at the `k`-th destructor call of the run, run this
//! script of one or two commands, on `g` or on `h`. [`reentry_cases`] enumerates them. The
//! model runs the script at the same point; what a correct `truncate` does there is the
//! protocol of #71 (the length is lowered and the element moved out before its destructor
//! runs, and the length is read again afterwards).
//!
//! Nothing here is on any path of a normal build or run: the module is a library of the
//! fuzzer's crate and only its tests and `oir-fuzz-borrow model` call it.

use onuri_interp::front::{Candidate, borrowck, compile_with, ref_params};
use onuri_interp::interp::{DebugChecks, Ext, Host, Machine, Memory, Val};
use onuri_interp::ir::Module;

/// The collection a driver exercises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Vec,
    FixedVec,
    Map,
    FixedMap,
    FixedString,
    Ring,
}

/// The element (for the maps: the value; the key is `u32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Elem {
    /// `u32`.
    Scalar,
    /// A plain struct of two slots.
    Pair,
    /// A resource: a struct with a destructor.
    Res,
    /// `Option<Res>`; an id divisible by three is `None`.
    OptRes,
    /// A collection: `Vec<u32>` in a `Vec`, `FixedVec<Res, 2>` in a `FixedVec`.
    Nested,
}

/// One driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Config {
    pub kind: Kind,
    pub elem: Elem,
    /// The capacity `N` of a fixed type (the largest state [`cases`] builds fills it).
    pub cap: u32,
    /// The collections are globals, so a destructor can reach them (fixed types only: a
    /// global `Vec` or `Map` cannot hold a resource, RFC-0012 §4.7.1).
    pub global: bool,
    /// RFC-0013 §11.4's physical mode: every growth reallocates.
    pub tight: bool,
    /// The injected `max_cap` of the heap types (`borrowck::test_only_max_cap`): growth past
    /// it traps or, for the `try_` methods, fails. `0`: the real limit.
    pub max_cap: u32,
    /// The run's heap limit in slots (`Machine::heap_limit`): an allocation past it fails, so
    /// `grow` and `rebuild` trap or, for the `try_` methods, give `false`. `0`: no limit.
    pub heap: u32,
}

impl Config {
    pub fn name(&self) -> String {
        format!(
            "{:?}<{:?}>{}{}{}{}",
            self.kind,
            self.elem,
            if self.heap() {
                String::new()
            } else {
                format!(" cap {}", self.cap)
            },
            if self.global { " global" } else { "" },
            if self.tight { " tight" } else { "" },
            if self.max_cap != 0 {
                format!(" max {}", self.max_cap)
            } else if self.heap != 0 {
                format!(" heap {}", self.heap)
            } else {
                String::new()
            }
        )
    }
    pub fn heap(&self) -> bool {
        matches!(self.kind, Kind::Vec | Kind::Map)
    }
    fn map(&self) -> bool {
        matches!(self.kind, Kind::Map | Kind::FixedMap)
    }
    /// The slots of one element of the buffer (an entry, for a map).
    fn slots(&self) -> u32 {
        let v = match self.elem {
            Elem::Scalar | Elem::Res => 1,
            Elem::Pair | Elem::OptRes => 2,
            Elem::Nested => 3,
        };
        if self.map() { v + 1 } else { v }
    }
    /// The element can be copied (`get` exists).
    fn copy(&self) -> bool {
        matches!(self.elem, Elem::Scalar | Elem::Pair)
    }
    /// Dropping an element may run a destructor.
    pub fn drops(&self) -> bool {
        match self.elem {
            Elem::Res | Elem::OptRes => true,
            Elem::Nested => self.kind != Kind::Vec && self.kind != Kind::Map,
            _ => false,
        }
    }
}

/// What a destructor prints before the id of its value.
pub const DROP: u32 = 1_000_000;

// The commands. `h`'s are `H + g's`.
pub const PUSH: u32 = 1;
pub const POP: u32 = 2;
pub const INSERT: u32 = 3;
pub const REMOVE: u32 = 4;
pub const SWAP_REMOVE: u32 = 5;
pub const SWAP: u32 = 6;
pub const TRUNCATE: u32 = 7;
pub const CLEAR: u32 = 8;
pub const GET: u32 = 9;
pub const LEN: u32 = 10;
pub const CAPACITY: u32 = 11;
pub const RESERVE: u32 = 12;
pub const TRY_RESERVE: u32 = 13;
pub const TRY_PUSH: u32 = 14;
pub const INDEX: u32 = 15;
pub const CONTAINS: u32 = 16;
pub const ENTRY_AT: u32 = 17;
pub const TRY_INSERT: u32 = 18;
pub const H: u32 = 20;
/// Ends the tape of a driver with locals with no dump: the collections are dropped as they
/// are, by their drop glue.
pub const LEAVE: u32 = 99;

/// The element type as written in source.
fn elem_ty(c: &Config) -> String {
    match c.elem {
        Elem::Scalar => "u32".into(),
        Elem::Pair => "P".into(),
        Elem::Res => "Conn".into(),
        Elem::OptRes => "Option<Conn>".into(),
        Elem::Nested if c.heap() => "Vec<u32>".into(),
        Elem::Nested => "FixedVec<Conn, 2>".into(),
    }
}

fn coll_ty(c: &Config) -> String {
    let t = elem_ty(c);
    match c.kind {
        Kind::Vec => format!("Vec<{t}>"),
        Kind::FixedVec => format!("FixedVec<{t}, {}>", c.cap),
        Kind::Map => format!("Map<u32, {t}>"),
        Kind::FixedMap => format!("FixedMap<u32, {t}, {}>", c.cap),
        Kind::FixedString => format!("FixedString<{}>", c.cap),
        Kind::Ring => format!("Ring<{t}, {}>", c.cap),
    }
}

/// The commands of receiver `r` (their numbers start after `base`), reading arguments with
/// `input(S)`.
fn dispatch(c: &Config, r: &str, base: u32, s: &str) -> String {
    let mut o = String::new();
    let mut cmd = |n: u32, body: &str| {
        o.push_str(&format!("        if op == {} {{ {body} }}\n", base + n));
    };
    let inp = format!("input({s})");
    let res_e = "match r { Ok(_) => { output(1); } Err(e) => { output(2); show(e); } }";
    let res_u = "match r { Ok(_) => { output(1); } Err(_) => { output(2); } }";
    let opt = "match r { Some(x) => { output(1); show(x); } None => { output(2); } }";
    match c.kind {
        Kind::Vec | Kind::FixedVec => {
            if c.kind == Kind::Vec {
                cmd(
                    PUSH,
                    &format!("let x = {inp}; let v = mk(x); {r}.push(v); output(1);"),
                );
                cmd(
                    INSERT,
                    &format!(
                        "let i = {inp}; let x = {inp}; let v = mk(x); {r}.insert(i, v); output(1);"
                    ),
                );
                cmd(CAPACITY, &format!("output({r}.capacity());"));
                cmd(
                    RESERVE,
                    &format!("let n = {inp}; {r}.reserve(n); output(1);"),
                );
                cmd(
                    TRY_RESERVE,
                    &format!("let n = {inp}; let r = {r}.try_reserve(n); {res_u}"),
                );
                cmd(
                    TRY_PUSH,
                    &format!("let x = {inp}; let v = mk(x); let r = {r}.try_push(v); {res_u}"),
                );
            } else {
                cmd(
                    PUSH,
                    &format!("let x = {inp}; let v = mk(x); let r = {r}.push(v); {res_e}"),
                );
                cmd(
                    INSERT,
                    &format!(
                        "let i = {inp}; let x = {inp}; let v = mk(x); let r = {r}.insert(i, v); {res_e}"
                    ),
                );
            }
            cmd(POP, &format!("let r = {r}.pop(); {opt}"));
            cmd(
                REMOVE,
                &format!("let i = {inp}; let x = {r}.remove(i); output(1); show(x);"),
            );
            cmd(
                SWAP_REMOVE,
                &format!("let i = {inp}; let x = {r}.swap_remove(i); output(1); show(x);"),
            );
            cmd(
                SWAP,
                &format!("let i = {inp}; let j = {inp}; {r}.swap(i, j); output(1);"),
            );
            cmd(
                TRUNCATE,
                &format!("let n = {inp}; {r}.truncate(n); output(1);"),
            );
            cmd(CLEAR, &format!("{r}.clear(); output(1);"));
            if c.copy() {
                cmd(GET, &format!("let i = {inp}; let r = {r}.get(i); {opt}"));
            }
            cmd(LEN, &format!("output({r}.len());"));
            if let Some(p) = peek(c, r, "i") {
                cmd(INDEX, &format!("let i = {inp}; {p}"));
            }
        }
        Kind::Map | Kind::FixedMap => {
            if c.kind == Kind::Map {
                cmd(
                    INSERT,
                    &format!(
                        "let k = {inp}; let x = {inp}; let v = mk(x); let r = {r}.insert(k, v); {opt}"
                    ),
                );
                cmd(
                    RESERVE,
                    &format!("let n = {inp}; {r}.reserve(n); output(1);"),
                );
                cmd(
                    TRY_RESERVE,
                    &format!("let n = {inp}; let r = {r}.try_reserve(n); {res_u}"),
                );
                cmd(
                    TRY_INSERT,
                    &format!(
                        "let k = {inp}; let x = {inp}; let v = mk(x); let r = {r}.try_insert(k, v); match r {{ Ok(o) => {{ output(1); match o {{ Some(x) => {{ output(1); show(x); }} None => {{ output(2); }} }} }} Err(_) => {{ output(2); }} }}"
                    ),
                );
            } else {
                cmd(
                    INSERT,
                    &format!(
                        "let k = {inp}; let x = {inp}; let v = mk(x); let r = {r}.insert(k, v); match r {{ Ok(o) => {{ output(1); match o {{ Some(x) => {{ output(1); show(x); }} None => {{ output(2); }} }} }} Err(e) => {{ output(2); output(e.key); {} }} }}",
                        // A resource cannot be moved out of the entry: it is dropped with it.
                        if c.copy() { "show(e.value);" } else { "" }
                    ),
                );
            }
            cmd(
                REMOVE,
                &format!("let k = {inp}; let r = {r}.remove(&k); {opt}"),
            );
            if c.copy() {
                cmd(GET, &format!("let k = {inp}; let r = {r}.get(&k); {opt}"));
                cmd(
                    ENTRY_AT,
                    &format!(
                        "let i = {inp}; let r = {r}.entry_at(i); match r {{ Some(e) => {{ output(1); output(e.key); show(e.value); }} None => {{ output(2); }} }}"
                    ),
                );
            }
            cmd(
                CONTAINS,
                &format!(
                    "let k = {inp}; if {r}.contains_key(&k) {{ output(1); }} else {{ output(2); }}"
                ),
            );
            cmd(LEN, &format!("output({r}.len());"));
        }
        Kind::FixedString => {
            cmd(
                PUSH,
                &format!(
                    "let x = {inp}; var r = 0u32; if x == 0 {{ match {r}.push_str(\"\") {{ Ok(_) => {{ r = 1; }} Err(_) => {{ r = 2; }} }} }} if x == 1 {{ match {r}.push_str(\"a\") {{ Ok(_) => {{ r = 1; }} Err(_) => {{ r = 2; }} }} }} if x == 2 {{ match {r}.push_str(\"bc\") {{ Ok(_) => {{ r = 1; }} Err(_) => {{ r = 2; }} }} }} if x == 3 {{ match {r}.push_str(\"def\") {{ Ok(_) => {{ r = 1; }} Err(_) => {{ r = 2; }} }} }} output(r);"
                ),
            );
            cmd(CLEAR, &format!("{r}.clear(); output(1);"));
            cmd(LEN, &format!("output({r}.byte_len());"));
        }
        Kind::Ring => {
            cmd(
                PUSH,
                &format!("let x = {inp}; let v = mk(x); let r = {r}.push(v); {res_e}"),
            );
            cmd(POP, &format!("let r = {r}.pop(); {opt}"));
            cmd(LEN, &format!("output({r}.len());"));
        }
    }
    o
}

/// Print element `i` of `r` in place, where the element type allows it.
fn peek(c: &Config, r: &str, i: &str) -> Option<String> {
    Some(match c.elem {
        Elem::Scalar => format!("output({r}[{i}]);"),
        Elem::Pair => format!("output({r}[{i}].a); output({r}[{i}].b);"),
        Elem::Res => format!("output({r}[{i}].id);"),
        Elem::OptRes => return None,
        Elem::Nested => format!("output({r}[{i}].len());"),
    })
}

/// Print the state of `r` and empty it.
fn dump(c: &Config, r: &str) -> String {
    let mut o = String::new();
    match c.kind {
        Kind::Vec | Kind::FixedVec => {
            o.push_str(&format!("output({r}.len()); "));
            if c.kind == Kind::Vec {
                o.push_str(&format!("output({r}.capacity()); "));
            }
            if let Some(p) = peek(c, r, "i") {
                o.push_str(&format!("for i in 0..{r}.len() {{ {p} }} "));
            }
            o.push_str(&format!(
                "loop {{ let r = {r}.pop(); match r {{ Some(x) => {{ show(x); }} None => {{ break; }} }} }} "
            ));
        }
        Kind::Map | Kind::FixedMap => {
            o.push_str(&format!("output({r}.len()); "));
            if c.copy() {
                o.push_str(&format!(
                    "for i in 0..{r}.len() {{ let r = {r}.entry_at(i); match r {{ Some(e) => {{ output(e.key); show(e.value); }} None => {{ output(999999); }} }} }} "
                ));
            }
            // Every key a case uses, in order: present or not, and (removing it) its value.
            o.push_str(&format!(
                "for k in 0u32..{} {{ if {r}.contains_key(&k) {{ output(1); }} else {{ output(2); }} }} ",
                KEYS
            ));
            o.push_str(&format!(
                "for k in 0u32..{} {{ let r = {r}.remove(&k); match r {{ Some(x) => {{ output(k); show(x); }} None => {{ }} }} }} output({r}.len()); ",
                KEYS
            ));
        }
        Kind::FixedString => {
            o.push_str(&format!(
                "output({r}.byte_len()); let s = {r}.as_str(); let b = s.as_bytes(); for i in 0..b.len() {{ output(b[i] as u32); }} "
            ));
        }
        Kind::Ring => {
            o.push_str(&format!(
                "output({r}.len()); loop {{ let r = {r}.pop(); match r {{ Some(x) => {{ show(x); }} None => {{ break; }} }} }} "
            ));
        }
    }
    o
}

/// The keys a map case uses are below this.
pub const KEYS: u32 = 12;

/// The driver program of `c`.
pub fn program(c: &Config) -> String {
    let t = elem_ty(c);
    let ct = coll_ty(c);
    let mut s = String::from("extern fn output(v: u32);\nextern fn input(i: u32) -> u32;\n");
    let res = matches!(c.elem, Elem::Res | Elem::OptRes) || (c.elem == Elem::Nested && !c.heap());
    if res {
        s.push_str("#[drop(close)] resource struct Conn { id: u32 }\n");
        if c.global {
            s.push_str(&format!(
                "fn close(c: Conn) {{ output({DROP} + c.id); let n = input(1); for _k in 0..n {{ let _ = step(2); }} }}\n"
            ));
        } else {
            s.push_str(&format!(
                "fn close(c: Conn) {{ output({DROP} + c.id); let _ = input(1); }}\n"
            ));
        }
    }
    match c.elem {
        Elem::Scalar => s.push_str(
            "fn mk(x: u32) -> u32 { return x; }\nfn show(x: u32) { output(x); }\n",
        ),
        Elem::Pair => s.push_str(
            "struct P { a: u32, b: u32 }\nfn mk(x: u32) -> P { return P { a: x, b: x + 7 }; }\nfn show(x: P) { output(x.a); output(x.b); }\n",
        ),
        Elem::Res => s.push_str(
            "fn mk(x: u32) -> Conn { return Conn { id: x }; }\nfn show(x: Conn) { output(x.id); }\n",
        ),
        Elem::OptRes => s.push_str(
            "fn mk(x: u32) -> Option<Conn> { if x % 3 == 0 { return None; } return Some(Conn { id: x }); }\nfn show(x: Option<Conn>) { match x { Some(c) => { output(c.id); } None => { output(0); } } }\n",
        ),
        Elem::Nested if c.heap() => s.push_str(
            "fn mk(x: u32) -> Vec<u32> { var a: Vec<u32> = Vec::new(); a.push(x); a.push(x + 100); a.push(7); a.truncate(2); return a; }\nfn show(x: Vec<u32>) { output(x.len()); output(x[0]); output(x[1]); }\n",
        ),
        Elem::Nested => s.push_str(
            "fn mk(x: u32) -> FixedVec<Conn, 2> { var a: FixedVec<Conn, 2> = FixedVec::new(); let _ = a.push(Conn { id: x }); let _ = a.push(Conn { id: x + 100 }); return a; }\nfn show(x: FixedVec<Conn, 2>) { output(x.len()); }\n",
        ),
    }
    let _ = t;
    let new = match c.kind {
        Kind::Vec => "Vec::new()",
        Kind::FixedVec => "FixedVec::new()",
        Kind::Map => "Map::new()",
        Kind::FixedMap => "FixedMap::new()",
        Kind::FixedString => "FixedString::new()",
        Kind::Ring => "Ring::new()",
    };
    if c.global {
        s.push_str(&format!(
            "global var G: {ct} = {new};\nglobal var HH: {ct} = {new};\n"
        ));
        s.push_str("fn step(s: u32) -> u32 {\n    let op = input(s);\n    if op == 0 { return 0; }\n    critical {\n");
        s.push_str(&dispatch(c, "G", 0, "s"));
        s.push_str(&dispatch(c, "HH", H, "s"));
        s.push_str("    }\n    return 1;\n}\n");
        s.push_str("#[entry] fn main() {\n    loop { if step(0) == 0 { break; } }\n");
        s.push_str(&format!(
            "    critical {{ {} }}\n    critical {{ {} }}\n}}\n",
            dump(c, "G"),
            dump(c, "HH")
        ));
    } else {
        s.push_str(&format!(
            "#[entry] fn main() {{\n    var g: {ct} = {new};\n    var hh: {ct} = {new};\n    loop {{\n        let op = input(0);\n        if op == 0 {{ break; }}\n        if op == {LEAVE} {{ return; }}\n"
        ));
        s.push_str(&dispatch(c, "g", 0, "0"));
        s.push_str(&dispatch(c, "hh", H, "0"));
        s.push_str(&format!(
            "    }}\n    {}\n    {}\n}}\n",
            dump(c, "g"),
            dump(c, "hh")
        ));
    }
    s
}

/// A compiled driver.
pub struct Driver {
    pub cfg: Config,
    pub src: String,
    pub module: Module,
    pub checks: DebugChecks,
}

/// Compile the driver of `c` (in its growth mode and with its `max_cap`).
pub fn driver(c: &Config) -> Result<Driver, String> {
    let src = program(c);
    let compile = || compile_with(&src, Candidate::A);
    let limited = || {
        if c.max_cap != 0 {
            borrowck::test_only_max_cap(c.max_cap, compile)
        } else {
            compile()
        }
    };
    let m = if c.tight {
        borrowck::test_only_tight_growth(limited)
    } else {
        limited()
    };
    let module = m.map_err(|d| format!("{}: {}\n{src}", c.name(), d.to_json()))?;
    let checks = ref_params(&src).map_err(|d| d.to_json())?;
    Ok(Driver {
        cfg: *c,
        src,
        module,
        checks,
    })
}

/// One run: the main tape, and the script a destructor runs (the number of the destructor
/// call it runs at, counted from 0 over the whole run, and its words: the command count,
/// then the commands).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Case {
    pub tape: Vec<u32>,
    pub hook: Option<(u32, Vec<u32>)>,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Done,
    /// A trap the program is allowed (a bounds check, an overflow, growth past the limit).
    Trap,
    /// Anything else: a fault of the interpreter or its debug checks, or the step budget.
    Fault(String),
}

/// What a run printed and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub out: Vec<u32>,
    pub end: End,
    /// The heap slots still live after a run that ended normally: a leak.
    pub live: u64,
}

struct TapeHost<'a> {
    case: &'a Case,
    pos: usize,
    hpos: usize,
    drops: u32,
    out: Vec<u32>,
}

impl Host for TapeHost<'_> {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        let u = |v: u32| {
            Ok(Ext::Ret(Val::Int {
                v: v as u64,
                signed: false,
                bits: 32,
            }))
        };
        match (name, args) {
            ("output", [Val::Int { v, .. }]) => {
                self.out.push(*v as u32);
                Ok(Ext::Ret(Val::Unit))
            }
            ("input", [Val::Int { v: 0, .. }]) => {
                self.pos += 1;
                u(self.case.tape.get(self.pos - 1).copied().unwrap_or(0))
            }
            // A destructor asks how many commands to run.
            ("input", [Val::Int { v: 1, .. }]) => {
                self.drops += 1;
                match &self.case.hook {
                    Some((at, script)) if *at == self.drops - 1 => {
                        self.hpos = 1;
                        u(script.first().copied().unwrap_or(0))
                    }
                    _ => u(0),
                }
            }
            ("input", [Val::Int { v: 2, .. }]) => {
                self.hpos += 1;
                u(self
                    .case
                    .hook
                    .as_ref()
                    .and_then(|h| h.1.get(self.hpos - 1))
                    .copied()
                    .unwrap_or(0))
            }
            _ => Err(format!("the model host has no extern `{name}`")),
        }
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

/// The instruction budget of one run: a hundred times what the longest case needs.
const STEPS: u64 = 400_000;

/// Run `case` on `module` (the driver's, or a mutant of it) with the debug checks on.
pub fn observed(module: &Module, checks: &DebugChecks, case: &Case) -> Outcome {
    observed_with(module, checks, case, 0)
}

/// [`observed`] with a heap limit of `heap` slots (0: none).
pub fn observed_with(module: &Module, checks: &DebugChecks, case: &Case, heap: u32) -> Outcome {
    let host = TapeHost {
        case,
        pos: 0,
        hpos: 0,
        drops: 0,
        out: Vec::new(),
    };
    let mut vm = match Machine::new(module, host) {
        Ok(vm) => vm,
        Err(d) => {
            return Outcome {
                out: Vec::new(),
                end: End::Fault(d.to_json()),
                live: 0,
            };
        }
    };
    vm.step_limit = Some(STEPS);
    vm.depth_limit = Some(200);
    if heap != 0 {
        vm.heap_limit = Some(heap as u64);
    }
    vm.enable_debug_checks(checks.clone());
    let end = match vm.run_entry() {
        Ok(_) => End::Done,
        Err(d) if d.kind == "trap" => End::Trap,
        Err(d) => End::Fault(d.msg.clone()),
    };
    let live = if end == End::Done {
        vm.heap_live_slots()
    } else {
        0
    };
    Outcome {
        out: std::mem::take(&mut vm.host.out),
        end,
        live,
    }
}

// ------------------------------------------------------------------ the reference model

/// The model's collection: element ids in order (for a map: (key, id) in insertion order),
/// and a `Vec`'s capacity.
#[derive(Debug, Clone, Default)]
struct Coll {
    items: Vec<(u32, u32)>,
    cap: u32,
    /// A `Map`: the size of its index table (it decides when a growth is a rebuild).
    table: u32,
}

struct World<'a> {
    cfg: Config,
    g: Coll,
    h: Coll,
    out: Vec<u32>,
    case: &'a Case,
    pos: usize,
    hpos: usize,
    drops: u32,
    /// The tape ended with [`LEAVE`].
    left: bool,
}

struct Trap;
type M<T> = Result<T, Trap>;

impl World<'_> {
    fn rd(&mut self, src: u32) -> u32 {
        if src == 0 {
            self.pos += 1;
            self.case.tape.get(self.pos - 1).copied().unwrap_or(0)
        } else {
            self.hpos += 1;
            self.case
                .hook
                .as_ref()
                .and_then(|h| h.1.get(self.hpos - 1))
                .copied()
                .unwrap_or(0)
        }
    }

    /// A destructor runs on the resource `id`.
    fn destroy(&mut self, id: u32) -> M<()> {
        self.out.push(DROP + id);
        self.drops += 1;
        let n = match &self.case.hook {
            Some((at, script)) if *at == self.drops - 1 => {
                self.hpos = 1;
                script.first().copied().unwrap_or(0)
            }
            _ => 0,
        };
        // Only a driver with globals runs commands in its destructor.
        if self.cfg.global {
            for _ in 0..n {
                self.step(2)?;
            }
        }
        Ok(())
    }

    /// The element `x` is dropped (by a collection, or at the end of `show`).
    fn drop_elem(&mut self, x: u32) -> M<()> {
        match self.cfg.elem {
            Elem::Res => self.destroy(x),
            Elem::OptRes if !x.is_multiple_of(3) => self.destroy(x),
            Elem::Nested if !self.cfg.heap() => {
                // `@drop.FixedVec<Conn, 2>`: in index order.
                self.destroy(x)?;
                self.destroy(x + 100)
            }
            _ => Ok(()),
        }
    }

    /// `show(x)`: print the value, then it is dropped.
    fn show(&mut self, x: u32) -> M<()> {
        match self.cfg.elem {
            Elem::Scalar => self.out.push(x),
            Elem::Pair => self.out.extend([x, x + 7]),
            Elem::Res => self.out.push(x),
            Elem::OptRes => self.out.push(if x.is_multiple_of(3) { 0 } else { x }),
            Elem::Nested if self.cfg.heap() => self.out.extend([2, x, x + 100]),
            Elem::Nested => self.out.push(2),
        }
        self.drop_elem(x)
    }

    fn peek(&mut self, x: u32) {
        match self.cfg.elem {
            Elem::Scalar | Elem::Res => self.out.push(x),
            Elem::Pair => self.out.extend([x, x + 7]),
            Elem::OptRes => {}
            Elem::Nested => self.out.push(2),
        }
    }

    fn coll(&mut self, h: bool) -> &mut Coll {
        if h { &mut self.h } else { &mut self.g }
    }

    fn max_cap(&self) -> u32 {
        if self.cfg.max_cap != 0 {
            return self.cfg.max_cap;
        }
        let size = match (self.cfg.map(), self.cfg.elem) {
            // An entry is the key and the value.
            (true, Elem::Scalar) => 8,
            (true, Elem::Pair) => 12,
            (false, Elem::Scalar) => 4,
            (false, Elem::Pair) => 8,
            _ => 16,
        };
        ((1u64 << 31) - 1) as u32 / size
    }

    /// Whether `slots` more heap slots fit under the run's limit. The live ones are both
    /// buffers and both index tables (the old buffer is freed after the new one is filled).
    fn fits(&self, slots: u32) -> bool {
        let es = self.cfg.slots();
        let live = (self.g.cap + self.h.cap) * es + self.g.table + self.h.table;
        self.cfg.heap == 0 || live + slots <= self.cfg.heap
    }

    /// `@Vec<T>.grow(need, try)`: `Ok(false)` is the failed `try`.
    fn grow(&mut self, h: bool, need: u32, try_: bool) -> M<bool> {
        let (maxc, tight) = (self.max_cap(), self.cfg.tight);
        let c = self.coll(h);
        if need <= c.cap {
            return Ok(true);
        }
        if need > maxc {
            return if try_ { Ok(false) } else { Err(Trap) };
        }
        let mut nc = need;
        if !tight {
            nc = nc.max(c.cap.checked_add(c.cap).ok_or(Trap)?).max(4);
        }
        let nc = nc.min(maxc);
        if !self.fits(nc * self.cfg.slots()) {
            return if try_ { Ok(false) } else { Err(Trap) };
        }
        self.coll(h).cap = nc;
        Ok(true)
    }

    /// `@Vec<T>.reserve(add, try)` / `@Map<K, V>.reserve(add, try)`.
    fn reserve(&mut self, h: bool, add: u32, try_: bool) -> M<bool> {
        let maxc = self.max_cap();
        let len = self.coll(h).items.len() as u32;
        if add > maxc - len {
            return if try_ { Ok(false) } else { Err(Trap) };
        }
        if self.cfg.map() {
            self.reserve_total(h, len + add, try_)
        } else {
            self.grow(h, len + add, try_)
        }
    }

    /// `@Map<K, V>.reserve_total(need, try)`: the entries, then an index table at most half
    /// full (a power of two, at least 8).
    fn reserve_total(&mut self, h: bool, need: u32, try_: bool) -> M<bool> {
        if !self.grow(h, need, try_)? {
            return Ok(false);
        }
        let tight = self.cfg.tight;
        let c = self.coll(h);
        let need2 = need.checked_add(need).ok_or(Trap)?;
        let small = if tight {
            need > c.items.len() as u32
        } else {
            need2 > c.table
        };
        if small {
            let mut t = 8u32;
            while t < need2 {
                t = t.checked_mul(2).ok_or(Trap)?;
            }
            // `rebuild`: a new table unless it has that size already (the tight mode always
            // moves it); the old one is freed after the new one is allocated.
            if (tight || t != c.table) && !self.fits(t) {
                return if try_ { Ok(false) } else { Err(Trap) };
            }
            self.coll(h).table = t;
        }
        Ok(true)
    }

    /// One command read from tape `src`; `false` at the end of the tape.
    fn step(&mut self, src: u32) -> M<bool> {
        let op = self.rd(src);
        if op == 0 {
            return Ok(false);
        }
        if op == LEAVE && src == 0 {
            self.left = true;
            return Ok(false);
        }
        let (h, op) = if op > H { (true, op - H) } else { (false, op) };
        let cfg = self.cfg;
        let heap = cfg.heap();
        match cfg.kind {
            Kind::Vec | Kind::FixedVec => self.step_vec(src, h, op, heap)?,
            Kind::Map | Kind::FixedMap => self.step_map(src, h, op, heap)?,
            Kind::FixedString => match op {
                PUSH => {
                    let x = self.rd(src);
                    let cap = cfg.cap;
                    let c = self.coll(h);
                    let r = if x > 3 {
                        0
                    } else if x > cap - c.items.len() as u32 {
                        2
                    } else {
                        let text: &[u8] = [&b""[..], b"a", b"bc", b"def"][x as usize];
                        c.items.extend(text.iter().map(|b| (0, *b as u32)));
                        1
                    };
                    self.out.push(r);
                }
                CLEAR => {
                    self.coll(h).items.clear();
                    self.out.push(1);
                }
                LEN => {
                    let n = self.coll(h).items.len() as u32;
                    self.out.push(n);
                }
                _ => {}
            },
            Kind::Ring => match op {
                PUSH => {
                    let x = self.rd(src);
                    // A ring of `N` slots holds `N` elements.
                    if self.coll(h).items.len() as u32 == cfg.cap {
                        self.out.push(2);
                        self.show(x)?;
                    } else {
                        self.coll(h).items.push((0, x));
                        self.out.push(1);
                    }
                }
                POP => {
                    if self.coll(h).items.is_empty() {
                        self.out.push(2);
                    } else {
                        let x = self.coll(h).items.remove(0).1;
                        self.out.push(1);
                        self.show(x)?;
                    }
                }
                LEN => {
                    let n = self.coll(h).items.len() as u32;
                    self.out.push(n);
                }
                _ => {}
            },
        }
        Ok(true)
    }

    fn step_vec(&mut self, src: u32, h: bool, op: u32, heap: bool) -> M<()> {
        let cfg = self.cfg;
        let len = |w: &mut Self| w.coll(h).items.len() as u32;
        match op {
            PUSH => {
                let x = self.rd(src);
                if heap {
                    let n = len(self);
                    self.grow(h, n + 1, false)?;
                    self.coll(h).items.push((0, x));
                    self.out.push(1);
                } else if len(self) == cfg.cap {
                    self.out.push(2);
                    self.show(x)?;
                } else {
                    self.coll(h).items.push((0, x));
                    self.out.push(1);
                }
            }
            TRY_PUSH if heap => {
                let x = self.rd(src);
                let n = len(self);
                if self.grow(h, n + 1, true)? {
                    self.coll(h).items.push((0, x));
                    self.out.push(1);
                } else {
                    // `try_push` drops the value it could not store.
                    self.drop_elem(x)?;
                    self.out.push(2);
                }
            }
            POP => match self.coll(h).items.pop() {
                Some((_, x)) => {
                    self.out.push(1);
                    self.show(x)?;
                }
                None => self.out.push(2),
            },
            INSERT => {
                let (i, x) = (self.rd(src), self.rd(src));
                let n = len(self);
                if i > n {
                    return Err(Trap);
                }
                if heap {
                    self.grow(h, n + 1, false)?;
                    self.coll(h).items.insert(i as usize, (0, x));
                    self.out.push(1);
                } else if n == cfg.cap {
                    self.out.push(2);
                    self.show(x)?;
                } else {
                    self.coll(h).items.insert(i as usize, (0, x));
                    self.out.push(1);
                }
            }
            REMOVE | SWAP_REMOVE => {
                let i = self.rd(src);
                if i >= len(self) {
                    return Err(Trap);
                }
                let c = self.coll(h);
                let x = if op == REMOVE {
                    c.items.remove(i as usize).1
                } else {
                    c.items.swap_remove(i as usize).1
                };
                self.out.push(1);
                self.show(x)?;
            }
            SWAP => {
                let (i, j) = (self.rd(src), self.rd(src));
                let n = len(self);
                if i >= n || j >= n {
                    return Err(Trap);
                }
                self.coll(h).items.swap(i as usize, j as usize);
                self.out.push(1);
            }
            TRUNCATE | CLEAR => {
                let n = if op == CLEAR { 0 } else { self.rd(src) };
                // #71's protocol: from the back, one at a time; the length is lowered and the
                // element moved out before its destructor runs, and read again afterwards.
                if cfg.drops() {
                    while len(self) > n {
                        let x = self.coll(h).items.pop().unwrap().1;
                        self.drop_elem(x)?;
                    }
                } else if n < len(self) {
                    self.coll(h).items.truncate(n as usize);
                }
                self.out.push(1);
            }
            GET if cfg.copy() => {
                let i = self.rd(src);
                match self.coll(h).items.get(i as usize).copied() {
                    Some((_, x)) => {
                        self.out.push(1);
                        self.show(x)?;
                    }
                    None => self.out.push(2),
                }
            }
            LEN => {
                let n = len(self);
                self.out.push(n);
            }
            CAPACITY if heap => {
                let c = self.coll(h).cap;
                self.out.push(c);
            }
            RESERVE if heap => {
                let n = self.rd(src);
                self.reserve(h, n, false)?;
                self.out.push(1);
            }
            TRY_RESERVE if heap => {
                let n = self.rd(src);
                let ok = self.reserve(h, n, true)?;
                self.out.push(if ok { 1 } else { 2 });
            }
            INDEX if cfg.elem != Elem::OptRes => {
                let i = self.rd(src);
                match self.coll(h).items.get(i as usize).copied() {
                    Some((_, x)) => self.peek(x),
                    None => return Err(Trap),
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn step_map(&mut self, src: u32, h: bool, op: u32, heap: bool) -> M<()> {
        let cfg = self.cfg;
        let find = |w: &mut Self, k: u32| w.coll(h).items.iter().position(|e| e.0 == k);
        match op {
            INSERT | TRY_INSERT if heap || op == INSERT => {
                let (k, x) = (self.rd(src), self.rd(src));
                let try_ = op == TRY_INSERT;
                let at = find(self, k);
                if try_ && at.is_none() {
                    let n = self.coll(h).items.len() as u32;
                    if !self.reserve_total(h, n + 1, true)? {
                        // `try_insert` drops the value it could not store.
                        self.drop_elem(x)?;
                        self.out.push(2);
                        return Ok(());
                    }
                }
                let old = match at {
                    Some(i) => Some(std::mem::replace(&mut self.coll(h).items[i].1, x)),
                    None => {
                        let n = self.coll(h).items.len() as u32;
                        if heap {
                            self.reserve_total(h, n + 1, false)?;
                        } else if n == cfg.cap {
                            // `Err(Entry { key, value })`.
                            self.out.extend([2, k]);
                            return if cfg.copy() {
                                self.show(x)
                            } else {
                                self.drop_elem(x)
                            };
                        }
                        self.coll(h).items.push((k, x));
                        None
                    }
                };
                if try_ || !heap {
                    self.out.push(1);
                }
                match old {
                    Some(o) => {
                        self.out.push(1);
                        self.show(o)?;
                    }
                    None => self.out.push(2),
                }
            }
            REMOVE => {
                let k = self.rd(src);
                match find(self, k) {
                    Some(i) => {
                        // The last entry fills the hole.
                        let x = self.coll(h).items.swap_remove(i).1;
                        // A `Map` rebuilds its index at the same size: the tight mode
                        // allocates a table for that, which a heap limit can refuse.
                        let table = self.coll(h).table;
                        if heap && cfg.tight && !self.fits(table) {
                            return Err(Trap);
                        }
                        self.out.push(1);
                        self.show(x)?;
                    }
                    None => self.out.push(2),
                }
            }
            GET if cfg.copy() => {
                let k = self.rd(src);
                match find(self, k) {
                    Some(i) => {
                        let x = self.coll(h).items[i].1;
                        self.out.push(1);
                        self.show(x)?;
                    }
                    None => self.out.push(2),
                }
            }
            ENTRY_AT if cfg.copy() => {
                let i = self.rd(src);
                match self.coll(h).items.get(i as usize).copied() {
                    Some((k, x)) => {
                        self.out.extend([1, k]);
                        self.show(x)?;
                    }
                    None => self.out.push(2),
                }
            }
            CONTAINS => {
                let k = self.rd(src);
                let r = if find(self, k).is_some() { 1 } else { 2 };
                self.out.push(r);
            }
            LEN => {
                let n = self.coll(h).items.len() as u32;
                self.out.push(n);
            }
            RESERVE if heap => {
                let n = self.rd(src);
                self.reserve(h, n, false)?;
                self.out.push(1);
            }
            TRY_RESERVE if heap => {
                let n = self.rd(src);
                let ok = self.reserve(h, n, true)?;
                self.out.push(if ok { 1 } else { 2 });
            }
            _ => {}
        }
        Ok(())
    }

    /// The driver's code after the command loop: print the state of a collection, empty it.
    fn dump(&mut self, h: bool) -> M<()> {
        let cfg = self.cfg;
        let n = self.coll(h).items.len() as u32;
        self.out.push(n);
        match cfg.kind {
            Kind::Vec | Kind::FixedVec => {
                if cfg.kind == Kind::Vec {
                    let c = self.coll(h).cap;
                    self.out.push(c);
                }
                for i in 0..self.coll(h).items.len() {
                    let x = self.coll(h).items[i].1;
                    self.peek(x);
                }
                while let Some((_, x)) = self.coll(h).items.pop() {
                    self.show(x)?;
                }
            }
            Kind::Map | Kind::FixedMap => {
                if cfg.copy() {
                    for i in 0..self.coll(h).items.len() {
                        let (k, x) = self.coll(h).items[i];
                        self.out.push(k);
                        self.show(x)?;
                    }
                }
                for k in 0..KEYS {
                    let r = if self.coll(h).items.iter().any(|e| e.0 == k) {
                        1
                    } else {
                        2
                    };
                    self.out.push(r);
                }
                for k in 0..KEYS {
                    if let Some(i) = self.coll(h).items.iter().position(|e| e.0 == k) {
                        let x = self.coll(h).items.swap_remove(i).1;
                        let table = self.coll(h).table;
                        if cfg.heap() && cfg.tight && !self.fits(table) {
                            return Err(Trap);
                        }
                        self.out.push(k);
                        self.show(x)?;
                    }
                }
                let n = self.coll(h).items.len() as u32;
                self.out.push(n);
            }
            Kind::FixedString => {
                let bytes: Vec<u32> = self.coll(h).items.iter().map(|e| e.1).collect();
                self.out.extend(bytes);
            }
            Kind::Ring => {
                while !self.coll(h).items.is_empty() {
                    let x = self.coll(h).items.remove(0).1;
                    self.show(x)?;
                }
            }
        }
        Ok(())
    }
}

/// What the reference model says `case` prints on the driver of `cfg`, and how many
/// destructor calls the run makes before the final dump (a re-entry script goes at one of
/// those).
pub fn expected(cfg: &Config, case: &Case) -> (Outcome, u32) {
    let mut w = World {
        cfg: *cfg,
        g: Coll::default(),
        h: Coll::default(),
        out: Vec::new(),
        case,
        pos: 0,
        hpos: 0,
        drops: 0,
        left: false,
    };
    let mut before_dump = 0;
    let mut run = |w: &mut World| -> M<()> {
        while w.step(0)? {}
        before_dump = w.drops;
        if w.left {
            // Locals are dropped in the reverse of their declaration, each by its glue: the
            // elements in index order (a map's entries in insertion order).
            for h in [true, false] {
                let items = std::mem::take(&mut w.coll(h).items);
                for (_, x) in items {
                    w.drop_elem(x)?;
                }
            }
            return Ok(());
        }
        w.dump(false)?;
        w.dump(true)
    };
    let end = match run(&mut w) {
        Ok(()) => End::Done,
        Err(Trap) => End::Trap,
    };
    if end == End::Trap {
        before_dump = w.drops;
    }
    (
        Outcome {
            out: w.out,
            end,
            live: 0,
        },
        before_dump,
    )
}

// ------------------------------------------------------------------ the cases

/// The commands on a collection of `len` elements (and `other` in the second instance) with
/// every argument in range and one past it. `new` is the id of a new element.
fn commands(c: &Config, len: u32, new: u32) -> Vec<Vec<u32>> {
    let mut v: Vec<Vec<u32>> = Vec::new();
    match c.kind {
        Kind::Vec | Kind::FixedVec => {
            v.push(vec![PUSH, new]);
            v.push(vec![POP]);
            for i in 0..=len + 1 {
                v.push(vec![INSERT, i, new]);
                v.push(vec![TRUNCATE, i]);
            }
            for i in 0..=len {
                v.push(vec![REMOVE, i]);
                v.push(vec![SWAP_REMOVE, i]);
                v.push(vec![INDEX, i]);
                if c.copy() {
                    v.push(vec![GET, i]);
                }
                for j in 0..=len {
                    v.push(vec![SWAP, i, j]);
                }
            }
            v.push(vec![CLEAR]);
            v.push(vec![LEN]);
            if c.kind == Kind::Vec {
                v.push(vec![CAPACITY]);
                v.push(vec![TRY_PUSH, new]);
                let big = if c.max_cap != 0 {
                    c.max_cap
                } else {
                    0x7fff_ffff
                };
                for n in [
                    0,
                    1,
                    2,
                    5,
                    big.saturating_sub(len),
                    big - len + 1,
                    big,
                    u32::MAX,
                ] {
                    v.push(vec![RESERVE, n]);
                    v.push(vec![TRY_RESERVE, n]);
                }
            }
        }
        Kind::Map | Kind::FixedMap => {
            // Keys 1..=len are present; 0 and len + 1 are not.
            for k in 0..=len + 1 {
                v.push(vec![INSERT, k, new]);
                v.push(vec![REMOVE, k]);
                v.push(vec![CONTAINS, k]);
                if c.copy() {
                    v.push(vec![GET, k]);
                    v.push(vec![ENTRY_AT, k]);
                }
                if c.kind == Kind::Map {
                    v.push(vec![TRY_INSERT, k, new]);
                }
            }
            v.push(vec![LEN]);
            if c.kind == Kind::Map {
                let big = if c.max_cap != 0 {
                    c.max_cap
                } else {
                    0x7fff_ffff
                };
                for n in [
                    0,
                    1,
                    2,
                    5,
                    big.saturating_sub(len),
                    big - len + 1,
                    big,
                    u32::MAX,
                ] {
                    v.push(vec![RESERVE, n]);
                    v.push(vec![TRY_RESERVE, n]);
                }
            }
        }
        Kind::FixedString => {
            for x in 0..4 {
                v.push(vec![PUSH, x]);
            }
            v.push(vec![CLEAR]);
            v.push(vec![LEN]);
        }
        Kind::Ring => {
            v.push(vec![PUSH, new]);
            v.push(vec![POP]);
            v.push(vec![LEN]);
        }
    }
    v
}

/// The commands that bring both instances to their start state: `g` holds `len` elements
/// (ids, or keys, from 1), `h` holds `other` (ids from 51). With `stale`, `g` is filled one
/// further and shrunk again, so the slot past its length holds an old element.
fn setup(c: &Config, len: u32, other: u32, stale: bool) -> Vec<u32> {
    let mut t = Vec::new();
    let put = |t: &mut Vec<u32>, base: u32, id: u32| match c.kind {
        Kind::Map | Kind::FixedMap => t.extend([base + INSERT, id % 50, id]),
        Kind::FixedString => t.extend([base + PUSH, 1]),
        _ => t.extend([base + PUSH, id]),
    };
    for i in 1..=len {
        put(&mut t, 0, i);
    }
    for i in 1..=other {
        put(&mut t, H, 50 + i);
    }
    if stale {
        match c.kind {
            Kind::Map | Kind::FixedMap => {
                put(&mut t, 0, len + 1);
                t.extend([REMOVE, len + 1]);
            }
            Kind::FixedString => {}
            _ => {
                put(&mut t, 0, len + 1);
                t.push(POP);
            }
        }
    }
    t
}

/// Every single-command case of `c` up to `n` elements, and with `pairs` every two-command
/// case as well.
pub fn cases(c: &Config, n: u32, pairs: bool) -> Vec<Case> {
    let mut out = Vec::new();
    let top = if c.heap() || c.kind == Kind::FixedString {
        n
    } else {
        n.min(c.cap)
    };
    for len in 0..=top {
        // The second instance never has the length of the first.
        let other = (len + 2) % (top + 1);
        let other = if other == len {
            (len + 1) % (top + 1)
        } else {
            other
        };
        for stale in [false, true] {
            // A full fixed collection cannot take the extra element, nor one at its limit.
            if stale && ((!c.heap() && len == c.cap) || (c.max_cap != 0 && len == c.max_cap)) {
                continue;
            }
            if stale && c.kind == Kind::FixedString {
                continue;
            }
            let pre = setup(c, len, other, stale);
            for (which, l) in [(0, len), (H, other)] {
                for new in [77, 78] {
                    // 78 is `None` for `Option<Res>`; elsewhere one new id is enough.
                    if new == 78 && c.elem != Elem::OptRes {
                        continue;
                    }
                    for cmd in commands(c, l, new) {
                        let mut first = cmd.clone();
                        first[0] += which;
                        let mut t = pre.clone();
                        t.extend(&first);
                        out.push(Case {
                            tape: t.clone(),
                            hook: None,
                        });
                        if pairs && which == 0 && new == 77 {
                            // The second command sees a length one less, the same or one more.
                            for cmd2 in commands(c, l + 1, 79) {
                                let mut t2 = t.clone();
                                t2.extend(&cmd2);
                                out.push(Case {
                                    tape: t2,
                                    hook: None,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    // Each case again with the collections left as they are, for their drop glue.
    if !c.global {
        let leave: Vec<Case> = out
            .iter()
            .map(|k| {
                let mut t = k.tape.clone();
                t.push(LEAVE);
                Case {
                    tape: t,
                    hook: None,
                }
            })
            .collect();
        out.extend(leave);
    }
    out.sort_by(|a, b| a.tape.cmp(&b.tape));
    out.dedup();
    out
}

/// The scripts a destructor may run: every command on `g` with arguments up to `n + 1`, a few
/// on `h`, and with `two` every pair of them.
fn scripts(c: &Config, n: u32, two: bool) -> Vec<Vec<u32>> {
    let mut one: Vec<Vec<u32>> = commands(c, n, 88);
    // Reads change nothing; one of each is enough inside a destructor.
    one.retain(|cmd| !matches!(cmd[0], GET | INDEX | CONTAINS | ENTRY_AT) || cmd[1] == 0);
    let mut h_cmds: Vec<Vec<u32>> = match c.kind {
        Kind::Vec | Kind::FixedVec => vec![
            vec![PUSH, 89],
            vec![POP],
            vec![CLEAR],
            vec![TRUNCATE, 1],
            vec![REMOVE, 0],
        ],
        Kind::Map | Kind::FixedMap => vec![vec![INSERT, 9, 89], vec![REMOVE, 1]],
        _ => Vec::new(),
    };
    for cmd in &mut h_cmds {
        cmd[0] += H;
    }
    one.extend(h_cmds);
    let mut out = Vec::new();
    for a in &one {
        let mut s = vec![1];
        s.extend(a);
        out.push(s);
        if two {
            for b in &one {
                let mut s = vec![2];
                s.extend(a);
                s.extend(b);
                out.push(s);
            }
        }
    }
    out
}

/// The re-entry cases of a driver with global collections: every single-command case in
/// which a destructor runs before the final dump, with every script at every such destructor
/// call. With `two`, scripts of two commands as well.
pub fn reentry_cases(c: &Config, n: u32, two: bool) -> Vec<Case> {
    if !c.global || !c.drops() {
        return Vec::new();
    }
    let all = scripts(c, n, two);
    let mut out = Vec::new();
    for base in cases(c, n, false) {
        let (_, drops) = expected(c, &base);
        // The command under test is the last one; destructor calls of the setup (the stale
        // variant's `pop`) come first and are not inside a generated function.
        let mut pre = base.clone();
        let last = last_command(c, &base.tape);
        pre.tape.truncate(last);
        let (_, before) = expected(c, &pre);
        for k in before..drops {
            for s in &all {
                out.push(Case {
                    tape: base.tape.clone(),
                    hook: Some((k, s.clone())),
                });
            }
        }
    }
    out
}

/// Where the last command of `tape` starts.
fn last_command(c: &Config, tape: &[u32]) -> usize {
    let (mut i, mut last) = (0, 0);
    while i < tape.len() {
        last = i;
        let op = if tape[i] > H { tape[i] - H } else { tape[i] };
        i += 1 + match (c.kind, op) {
            (Kind::Map | Kind::FixedMap, INSERT | TRY_INSERT) => 2,
            (_, INSERT | SWAP) => 2,
            (_, POP | CLEAR | LEN | CAPACITY) => 0,
            _ => 1,
        };
    }
    last
}

/// A case on which a module and the model disagree.
#[derive(Debug, Clone)]
pub struct Mismatch {
    pub case: Case,
    pub want: Outcome,
    pub got: Outcome,
}

impl Mismatch {
    pub fn describe(&self) -> String {
        format!(
            "tape {:?} hook {:?}\n  model:   {:?} {:?}\n  program: {:?} {:?}",
            self.case.tape,
            self.case.hook,
            self.want.out,
            self.want.end,
            self.got.out,
            self.got.end
        )
    }
}

/// The cases of one driver with what the model says of each.
pub struct Suite {
    pub cfg: Config,
    pub cases: Vec<(Case, Outcome)>,
}

/// The suite of `c`: [`cases`] and [`reentry_cases`] up to `n` elements. `deep`: two-command
/// cases and two-command scripts as well.
pub fn suite(c: &Config, n: u32, deep: bool) -> Suite {
    let mut all = cases(c, n, deep);
    all.extend(reentry_cases(c, n, deep));
    Suite {
        cfg: *c,
        cases: all
            .into_iter()
            .map(|k| {
                let want = expected(c, &k).0;
                (k, want)
            })
            .collect(),
    }
}

/// Run every case of `suite` on `module`; the first disagreement with the model, if any.
pub fn validate(suite: &Suite, module: &Module, checks: &DebugChecks) -> Option<Mismatch> {
    for (case, want) in &suite.cases {
        let got = observed_with(module, checks, case, suite.cfg.heap);
        if got != *want {
            return Some(Mismatch {
                case: case.clone(),
                want: want.clone(),
                got,
            });
        }
    }
    None
}

/// The growth modes and limits of a heap kind: (tight growth, `max_cap`, heap slots). With
/// tight growth the injected capacity limit is `n`, so the largest state is at the limit; the
/// heap limits let the first buffer (and table) in and refuse the next growth.
fn limits(n: u32, kind: Kind, elem: Elem) -> Vec<(bool, u32, u32)> {
    // Without tight growth the first buffer has four slots: the limit is past that, so that
    // one growth with elements to copy happens below it.
    let mut v = vec![
        (false, 0, 0),
        (true, 0, 0),
        (false, n.max(4) + 2, 0),
        (true, n, 0),
    ];
    if elem != Elem::Nested {
        let es = match elem {
            Elem::Scalar | Elem::Res => 1,
            _ => 2,
        };
        if kind == Kind::Map {
            // Four entries and the first table (8) fit; eight entries do not.
            v.push((false, 0, 4 * (es + 1) + 8 + 2));
            v.push((true, 0, n * (es + 1) + 8));
        } else {
            v.push((false, 0, 6 * es));
            v.push((true, 0, (n + 1) * es));
        }
    }
    v
}

/// The drivers of the validation: every collection kind with every element class it can
/// hold, the heap kinds also in the tight growth mode and with a small injected capacity
/// limit, the fixed kinds as globals (so destructors re-enter) and once as locals. `n` is the
/// largest number of elements.
pub fn configs(n: u32) -> Vec<Config> {
    let mut out = Vec::new();
    let elems = [
        Elem::Scalar,
        Elem::Pair,
        Elem::Res,
        Elem::OptRes,
        Elem::Nested,
    ];
    for elem in elems {
        for (tight, max_cap, heap) in limits(n, Kind::Vec, elem) {
            out.push(Config {
                kind: Kind::Vec,
                elem,
                cap: 0,
                global: false,
                tight,
                max_cap,
                heap,
            });
        }
        for global in [true, false] {
            out.push(Config {
                kind: Kind::FixedVec,
                elem,
                cap: n,
                global,
                tight: false,
                max_cap: 0,
                heap: 0,
            });
        }
    }
    for elem in [Elem::Scalar, Elem::Pair, Elem::Res, Elem::OptRes] {
        for (tight, max_cap, heap) in limits(n, Kind::Map, elem) {
            out.push(Config {
                kind: Kind::Map,
                elem,
                cap: 0,
                global: false,
                tight,
                max_cap,
                heap,
            });
        }
        for global in [true, false] {
            out.push(Config {
                kind: Kind::FixedMap,
                elem,
                cap: n,
                global,
                tight: false,
                max_cap: 0,
                heap: 0,
            });
        }
    }
    // A ring has no generated function (its methods are lowered in place, on atomics); it is
    // driven like the others. Its capacity is a power of two.
    for global in [true, false] {
        out.push(Config {
            kind: Kind::Ring,
            elem: Elem::Scalar,
            cap: n.next_power_of_two().max(2),
            global,
            tight: false,
            max_cap: 0,
            heap: 0,
        });
    }
    for global in [true, false] {
        out.push(Config {
            kind: Kind::FixedString,
            elem: Elem::Scalar,
            cap: n + 1,
            global,
            tight: false,
            max_cap: 0,
            heap: 0,
        });
    }
    out
}

/// The driver a hand-written edit script (`mutate::apply_script`) is run on, and the script
/// with its function names changed to that driver's. The scripts of `tests/data/holes` name
/// the functions of the programs they were found on (`@Vec<u32>.pop`,
/// `@FixedVec<Conn, 8>.truncate`); the drivers have the same functions for the same element
/// types, a fixed type with capacity `n`.
pub fn script_target(script: &str, n: u32) -> Option<(Config, String)> {
    let name = script
        .lines()
        .find_map(|l| l.strip_prefix("fn @").or(l.strip_prefix("clone @")))?;
    let (kind, rest) = if let Some(r) = name.strip_prefix("FixedVec<") {
        (Kind::FixedVec, r)
    } else if let Some(r) = name.strip_prefix("Vec<") {
        (Kind::Vec, r)
    } else if let Some(r) = name.strip_prefix("FixedMap<u32, ") {
        (Kind::FixedMap, r)
    } else {
        (Kind::Map, name.strip_prefix("Map<u32, ")?)
    };
    let elem = if rest.starts_with("u32") {
        Elem::Scalar
    } else if rest.starts_with("Conn") {
        Elem::Res
    } else if rest.starts_with("Option<Conn>") {
        Elem::OptRes
    } else if rest.starts_with("Vec<u32>") || rest.starts_with("FixedVec<Conn, 2>") {
        Elem::Nested
    } else if rest.starts_with('P') {
        Elem::Pair
    } else {
        return None;
    };
    let fixed = matches!(kind, Kind::FixedVec | Kind::FixedMap);
    let cfg = Config {
        kind,
        elem,
        cap: if fixed { n } else { 0 },
        global: fixed,
        tight: false,
        max_cap: 0,
        heap: 0,
    };
    // `FixedVec<Conn, 8>` is the driver's `FixedVec<Conn, n>`.
    let mut text = script.to_string();
    if fixed {
        let t = elem_ty(&cfg);
        for old in 1..=64u32 {
            if old != n && !(elem == Elem::Nested && old == 2) {
                text = text.replace(&format!("{t}, {old}>"), &format!("{t}, {n}>"));
            }
        }
    }
    Some((cfg, text))
}

/// Whether the suite of the script's driver (up to `n` elements) kills the mutant the script
/// makes: the case that does, `Ok(None)` when every case agrees with the model.
pub fn kills_script(script: &str, n: u32, deep: bool) -> Result<Option<Mismatch>, String> {
    let (cfg, text) = script_target(script, n).ok_or("the script names no driver's function")?;
    let d = driver(&cfg)?;
    let suite = suite(&cfg, n, deep);
    if let Some(m) = validate(&suite, &d.module, &d.checks) {
        return Err(format!(
            "{}: the driver disagrees with the model\n{}",
            cfg.name(),
            m.describe()
        ));
    }
    let mut m = d.module.clone();
    crate::mutate::apply_script(&mut m, &text)?;
    onuri_interp::check::check(&m).map_err(|e| e[0].to_json())?;
    Ok(validate(&suite, &m, &d.checks))
}

/// The drivers of [`configs`] by family: one collection kind with one element class, in
/// every growth mode and limit, as locals and as globals.
pub fn families(n: u32) -> Vec<Vec<Config>> {
    let mut out: Vec<Vec<Config>> = Vec::new();
    for c in configs(n) {
        match out
            .iter_mut()
            .find(|f| f[0].kind == c.kind && f[0].elem == c.elem)
        {
            Some(f) => f.push(c),
            None => out.push(vec![c]),
        }
    }
    out
}

/// The drivers of a family with their suites, the cheapest suite first. `None` when a driver
/// does not compile or disagrees with the model as generated.
pub fn family(configs: &[Config], n: u32, deep: bool) -> Option<Vec<(Driver, Suite)>> {
    let mut out = Vec::new();
    for c in configs {
        let d = driver(c).ok()?;
        let s = suite(c, n, deep);
        if validate(&s, &d.module, &d.checks).is_some() {
            return None;
        }
        out.push((d, s));
    }
    out.sort_by_key(|(_, s)| s.cases.len());
    Some(out)
}
