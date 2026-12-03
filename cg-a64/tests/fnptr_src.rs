//! RFC-0011 core steps 1–2 from source on AArch64: programs that use function pointer types,
//! `unsafe fn`, capabilities in the type and `#[layout(c)]` structs agree with the
//! interpreter on `a64-sim` and give the expected output (`oracle.rs` runs them under
//! `qemu-aarch64` and natively), and a foreign entry checks its function-pointer parameters
//! for null (N2d) and a foreign pointer's function-pointer result (N2b).

#[path = "../../cg-x64/tests/corpus/mod.rs"]
mod corpus;
mod fnptr_src_corpus;

use a64_sim::mem::{PROT_EXEC, PROT_READ};
use a64_sim::{Config, Machine, Signal, Stop};
use cg_a64::lower::{lower, trap_kind};
use corpus::{End, interp};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::Module;

fn compile(src: &str) -> Module {
    compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}\n{src}", d.to_json()))
}

fn trap_at(m: &Machine, pc: u64) -> &'static str {
    let mut w = [0u8; 4];
    m.mem.read(pc, &mut w, PROT_EXEC).unwrap();
    trap_kind(u32::from_le_bytes(w)).unwrap_or_else(|| panic!("SIGILL at {pc:#x} is not a trap"))
}

fn sim(elf: &[u8]) -> (Vec<u32>, End) {
    let mut m = Machine::spawn(Config::default(), elf, &[b"prog"], &[]).unwrap();
    let end = match m.run(1_000_000_000) {
        Stop::Exit(0) => End::Ok,
        Stop::Signal {
            sig: Signal::Ill,
            pc,
            ..
        } => {
            trap_at(&m, pc);
            End::Trap
        }
        s => panic!("{s}"),
    };
    let out = String::from_utf8_lossy(&m.stdout)
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    (out, end)
}

#[test]
fn source_programs_agree_with_the_interpreter() {
    for (name, src, want, trap) in fnptr_src_corpus::programs() {
        let m = compile(src);
        let (out, end, _) = interp(&m, &[]);
        let want_end = if trap { End::Trap } else { End::Ok };
        assert_eq!(
            (&out, &end),
            (&want, &want_end),
            "{name} on the interpreter"
        );
        let elf = lower(&m).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(sim(&elf), (want, want_end), "{name} on a64-sim");
    }
}

const RET_AT: u64 = 0x7000_0000;
const STUB_AT: u64 = 0x7100_0000;

/// `movz`/`movk` words that set X`rd` to `v`.
fn mov64(rd: u32, v: u64) -> Vec<u32> {
    (0..4)
        .map(|hw| {
            let imm = ((v >> (16 * hw)) & 0xFFFF) as u32;
            let base = if hw == 0 { 0xD280_0000 } else { 0xF280_0000 };
            base | (hw << 21) | (imm << 5) | rd
        })
        .collect()
}

const ENTRIES: &str = "
fn seven() -> u32 { return 7; }
#[export(\"run_cb\")] pub fn run_cb(f: unsafe fn(u32) -> u32) -> u32 { return unsafe { f(2) }; }
#[export(\"run_get\")] pub fn run_get(g: unsafe fn() -> unsafe fn() -> u32) -> u32 {
    let h = unsafe { g() };
    return unsafe { h() };
}
#[layout(c)] pub struct U { cb: Option<#[cap(ui_thread)] unsafe fn(u32) -> u32> }
#[layout(c)] pub struct P { cb: Option<unsafe fn(u32) -> u32> }
#[export(\"run_ui\")] #[cap(ui_thread)] pub fn run_ui(u: &U) -> u32 {
    let c = u.cb;
    match c { Some(f) => { return unsafe { f(1) }; } None => { return 0; } }
}
#[export(\"run_plain\")] pub fn run_plain(p: &P) -> u32 {
    let c = p.cb;
    match c { Some(f) => { return unsafe { f(1) }; } None => { return 0; } }
}
#[entry] fn main() { }
";

/// Where `enter` puts a one-field `#[layout(c)]` table that holds the stub's address, as C
/// would install a callback.
const TABLE_AT: u64 = STUB_AT + 0x800;

/// Enters the export `sym` with `x0`, as C would, with a stub at `STUB_AT` that returns
/// `stub_x0`: the value in X0, or the trap kind.
fn enter(sym: &str, x0: u64, stub_x0: u64) -> Result<u64, &'static str> {
    let elf = lower(&compile(ENTRIES)).unwrap();
    let mut m = Machine::spawn(Config::default(), &elf, &[b"prog"], &[]).unwrap();
    assert!(m.mem.map(RET_AT, 4096, PROT_READ | PROT_EXEC));
    m.mem
        .write(RET_AT, &0xD420_0EE0u32.to_le_bytes(), true) // BRK #0x77
        .unwrap();
    assert!(m.mem.map(STUB_AT, 4096, PROT_READ | PROT_EXEC));
    let mut code = mov64(0, stub_x0);
    code.push(0xD65F_03C0); // ret
    let bytes: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    m.mem.write(STUB_AT, &bytes, true).unwrap();
    m.mem.write(TABLE_AT, &STUB_AT.to_le_bytes(), true).unwrap();
    m.sp -= 64;
    m.pc = cg_a64::elf::symbols(&elf)
        .into_iter()
        .find(|(n, _)| n == sym)
        .unwrap()
        .1;
    m.x[30] = RET_AT;
    m.x[0] = x0;
    match m.run(1_000_000) {
        Stop::Breakpoint { pc: RET_AT, .. } => Ok(m.x[0]),
        Stop::Signal {
            sig: Signal::Ill,
            pc,
            ..
        } => Err(trap_at(&m, pc)),
        s => panic!("{sym}: {s}"),
    }
}

/// N2d: C passes NULL for an `unsafe fn` parameter: the entry traps before the call.
#[test]
fn null_function_pointer_argument_traps() {
    assert_eq!(enter("run_cb", 0, 0), Err("trap"));
    assert_eq!(enter("run_cb", STUB_AT, 99), Ok(99));
}

/// N2b: a foreign pointer returns NULL where its type is a non-`Option` `unsafe fn`.
#[test]
fn null_function_pointer_result_traps() {
    assert_eq!(enter("run_get", STUB_AT, 0), Err("trap"));
    // A stub that returns its own address: `h` is the stub, which returns STUB_AT again.
    assert_eq!(enter("run_get", STUB_AT, STUB_AT), Ok(STUB_AT));
}

// ---------------------------------------------------------------- with #128's class checks

/// Runs `src` on the interpreter and on `a64-sim`: (output, end) on both, which must agree.
fn both_src(src: &str) -> (Vec<u32>, End) {
    let m = compile(src);
    let (out, end, _) = interp(&m, &[]);
    let elf = lower(&m).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let (n_out, n_end) = sim(&elf);
    assert!(
        n_out == out && n_end == end,
        "interpreter {out:?} vs a64-sim {n_out:?}\n{src}"
    );
    (out, end)
}

/// The frontend's coercions land inside the class each call checks (ADR-0022): a `no_heap`
/// function behind a plain pointer, a plain function behind a `ui_thread` pointer, a `ui_thread`
/// function behind its own type, and `fn` behind `unsafe fn` all run, on both.
#[test]
fn source_coercions_stay_inside_their_class() {
    let src = "
extern fn output(v: u32);
#[cap(no_heap)] fn sq(x: u32) -> u32 { return x * x; }
fn plain(x: u32) -> u32 { return x + 1; }
#[cap(ui_thread)] fn ui(x: u32) -> u32 { return x + 100; }
#[cap(ui_thread)] fn on_ui() {
    let a: #[cap(ui_thread)] fn(u32) -> u32 = ui;
    output(a(1));
    let b: #[cap(ui_thread)] fn(u32) -> u32 = plain;
    output(b(1));
    let c: #[cap(ui_thread)] fn(u32) -> u32 = sq;
    output(c(3));
}
#[export(\"start\")] #[cap(ui_thread)] pub fn start() { on_ui(); }
#[entry] fn main() {
    let p: fn(u32) -> u32 = sq;
    output(p(4));
    let u: unsafe fn(u32) -> u32 = plain;
    output(unsafe { u(9) });
}
";
    assert_eq!(both_src(src), (vec![16, 10], End::Ok));
}

/// The thread rule of ADR-0022 is conservative for source callback tables: a function stored
/// in a `#[layout(c)]` table (memory) is an any-thread root on a native target, so one that
/// touches a plain `global var` is rejected by `cg-a64` (`thread_shared_global`), while the
/// one-thread interpreter runs it. A `#[cap(ui_thread)]` callback type keeps it on the UI
/// thread and is accepted.
#[test]
fn stored_source_callbacks_are_any_thread_roots() {
    let src = |cap: &str| {
        format!(
            "
extern fn output(v: u32);
global var COUNT: u32 = 0;
#[layout(c)] struct Table {{ on_tick: Option<{cap}unsafe fn()> }}
{cap}fn tick() {{ COUNT += 1; }}
{cap}fn run() {{
    var t = Table {{ on_tick: Some(tick) }};
    let f = t.on_tick;
    match f {{ Some(g) => {{ unsafe {{ g(); }} }} None => {{ }} }}
    output(COUNT);
}}
{{entry}}
"
        )
    };
    // No export: only `main` runs, so the stored callback is the only route to another thread.
    let m = compile(&src("").replace("{entry}", "#[entry] fn main() { run(); }"));
    let e = lower(&m).expect_err("a stored callback touching a plain global");
    assert!(
        e.contains("thread_shared_global") && e.contains("is stored to memory"),
        "{e}"
    );
    let ui = src("#[cap(ui_thread)] ").replace(
        "{entry}",
        "#[export(\"start\")] #[cap(ui_thread)] pub fn start() { run(); }\n#[entry] fn main() { }",
    );
    let m = compile(&ui);
    lower(&m).unwrap_or_else(|e| panic!("{e}\n{ui}"));
}

/// RFC-0011 §10.7 C10 / ADR-0022: a C function installed in an
/// `Option<#[cap(ui_thread)] unsafe fn>` field and called from Onuri traps `fnptr_class`: the
/// field's type promises an Onuri `ui_thread` function, and the C function is in no class
/// table. The same C function behind a plain `Option<unsafe fn>` field is foreign code and
/// runs.
#[test]
fn c_installed_function_behind_a_ui_thread_field_traps() {
    assert_eq!(enter("run_ui", TABLE_AT, 5), Err("fnptr_class"));
    assert_eq!(enter("run_plain", TABLE_AT, 5), Ok(5));
}
