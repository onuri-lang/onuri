//! RFC-0008 modules: packages of several files, imports, visibility, separate checking
//! against interfaces, exports and per-module capabilities.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use onuri_interp::Diag;
use onuri_interp::front::modules::{Package, Parsed, compile_dir, compile_package};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::Module;

fn dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/modules")
        .join(name)
}

fn outputs(m: &Module, input: &[u32]) -> Vec<u32> {
    let mut vm = Machine::new(m, TaskHost::new(input.to_vec())).unwrap();
    vm.run_entry().unwrap();
    vm.host.output.clone()
}

/// Compiles an in-memory package.
fn pkg(files: &[(&str, &str)]) -> Result<Package, Diag> {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(f, s)| (f.to_string(), s.to_string()))
        .collect();
    compile_package(&files, Candidate::A)
}

fn err(files: &[(&str, &str)]) -> Diag {
    match pkg(files) {
        Ok(_) => panic!("expected an error"),
        Err(d) => d,
    }
}

fn field<'d>(d: &'d Diag, k: &str) -> &'d str {
    d.extra
        .iter()
        .find(|(x, _)| *x == k)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("no `{k}` in {}", d.to_json()))
}

const CASES: &[&[u32]] = &[
    &[3, 1000000, 4, 1000001, 5],
    &[7],
    &[1000001, 9],
    &[4294967295, 1000000, 2, 1000001, 3],
];

#[test]
fn package_runs_like_the_flattened_file() {
    let p = compile_dir(&dir("calc"), Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    let flat = compile_with(
        &std::fs::read_to_string(dir("calc.flat.onu")).unwrap(),
        Candidate::A,
    )
    .unwrap();
    for c in CASES {
        assert_eq!(outputs(&p.module, c), outputs(&flat, c), "{c:?}");
    }
    assert_eq!(outputs(&p.module, CASES[0])[0], 35);
    assert!(p.module.func("@onuri_mix").is_some());
    assert_eq!(p.file_of("@pkg.lexer.classify"), Some("lexer.onu"));
    assert_eq!(p.file_of("@drop.pkg.lexer.Lexer"), Some("lexer.onu"));
}

#[test]
fn import_cycle_is_rejected_with_the_files() {
    let d = compile_dir(&dir("cycle"), Candidate::A).unwrap_err();
    assert_eq!(d.kind, "module");
    assert!(d.msg.contains("import cycle"), "{}", d.to_json());
    assert!(
        d.msg.contains("a.onu") && d.msg.contains("b.onu"),
        "{}",
        d.msg
    );
    assert!(["a.onu", "b.onu"].contains(&field(&d, "file")));
    assert_eq!(d.line, 1);
}

#[test]
fn private_item_needs_pub() {
    let d = compile_dir(&dir("private"), Candidate::A).unwrap_err();
    assert!(d.msg.contains("is private"), "{}", d.to_json());
    assert_eq!(field(&d, "file"), "main.onu");
    assert_eq!(field(&d, "defined_in"), "util.onu");
    assert_eq!(d.line, 2);
    // Through a module path too, and from a body.
    let d = err(&[
        (
            "main.onu",
            "use pkg::util;\n#[entry]\nfn main() -> u32 {\n return util::helper(2); }",
        ),
        ("util.onu", "fn helper(x: u32) -> u32 { return x; }"),
    ]);
    assert!(d.msg.contains("is private"), "{}", d.to_json());
    assert_eq!(d.line, 4);
}

#[test]
fn names_are_per_module() {
    // Two private `f`s and two `pub fn g`s in different modules coexist.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a;\nuse pkg::b;\nfn f() -> u32 { return 100; }\n#[entry]\nfn main() -> u32 { return a::g() + b::g() + f(); }",
        ),
        (
            "a.onu",
            "fn f() -> u32 { return 1; }\npub fn g() -> u32 { return f(); }",
        ),
        (
            "b.onu",
            "fn f() -> u32 { return 20; }\npub fn g() -> u32 { return f(); }",
        ),
    ])
    .unwrap();
    let names: Vec<&str> = p.module.fns.iter().map(|f| f.name.as_str()).collect();
    for n in [
        "@f", "@main", "@pkg.a.f", "@pkg.a.g", "@pkg.b.f", "@pkg.b.g",
    ] {
        assert!(names.contains(&n), "{names:?}");
    }
    let mut vm = Machine::new(&p.module, TaskHost::new(vec![])).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => assert_eq!(v, 121),
        o => panic!("{o:?}"),
    }
}

#[test]
fn duplicate_and_colliding_names() {
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        ("a.onu", "fn f() {}\nstruct f { x: u32 }"),
    ]);
    assert!(d.msg.contains("defined more than once"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 2));
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nfn f() {}\n#[entry]\nfn main() {}",
        ),
        ("a.onu", "pub fn f() {}"),
    ]);
    assert!(d.msg.contains("collides with the item"), "{}", d.to_json());
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nuse pkg::b::f;\n#[entry]\nfn main() {}",
        ),
        ("a.onu", "pub fn f() {}"),
        ("b.onu", "pub fn f() {}"),
    ]);
    assert!(d.msg.contains("imported twice"), "{}", d.to_json());
    // An item and a child module of the same name.
    let d = err(&[
        ("main.onu", "fn net() {}\n#[entry]\nfn main() {}"),
        ("net/tcp.onu", "pub fn f() {}"),
    ]);
    assert!(d.msg.contains("child module"), "{}", d.to_json());
}

#[test]
fn unknown_imports_name_candidates() {
    let d = err(&[
        ("main.onu", "use pkg::util::dobule;\n#[entry]\nfn main() {}"),
        ("util.onu", "pub fn double() {}"),
    ]);
    assert!(
        d.msg.contains("no item `dobule` in `pkg::util`"),
        "{}",
        d.to_json()
    );
    assert!(field(&d, "candidates").contains("pkg::util::double"));
    let d = err(&[("main.onu", "use pkg::nowhere::x;\n#[entry]\nfn main() {}")]);
    assert!(
        d.msg.contains("no module `pkg::nowhere`"),
        "{}",
        d.to_json()
    );
    let d = err(&[("main.onu", "use util::x;\n#[entry]\nfn main() {}")]);
    assert!(d.msg.contains("absolute"), "{}", d.to_json());
    // Not imported: the error says which `use` brings it in.
    let d = err(&[
        (
            "main.onu",
            "#[entry]\nfn main() -> u32 { return double(2); }",
        ),
        ("util.onu", "pub fn double(x: u32) -> u32 { return x * 2; }"),
    ]);
    assert!(d.msg.contains("not in scope"), "{}", d.to_json());
    assert_eq!(field(&d, "candidates"), "use pkg::util::double;");
}

#[test]
fn directory_segments_and_nested_modules() {
    // `backend` has no file: it is only a path segment, and `backend::x64::pick` walks it.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::backend;\n#[entry]\nfn main() -> u32 { let r = backend::x64::pick(3); return backend::thumb::id(r); }",
        ),
        (
            "backend/x64.onu",
            "pub enum Reg { Rax, Rcx(u32) }\npub fn pick(n: u32) -> Reg { return Reg::Rcx(n); }",
        ),
        (
            "backend/thumb.onu",
            "use pkg::backend::x64::Reg;\npub fn id(r: Reg) -> u32 { match r { Reg::Rax => { return 0; } Reg::Rcx(n) => { return n; } } }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert!(p.module.func("@pkg.backend.x64.pick").is_some());
}

#[test]
fn pub_global_var_is_rejected() {
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::N;\n#[entry]\nfn main() -> u32 { return N; }",
        ),
        ("a.onu", "\npub global var N: u32 = 1;"),
    ]);
    assert!(d.msg.contains("pub global var"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 2));
    // A `pub const` and an atomic `pub global` are fine.
    pkg(&[
        (
            "main.onu",
            "use pkg::a::{N, HITS};\n#[entry]\nfn main() -> u32 { HITS.store(N); return HITS.load(); }",
        ),
        (
            "a.onu",
            "pub const N: u32 = 5;\npub global HITS: Atomic<u32> = 0;",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

#[test]
fn pub_fn_cannot_expose_a_private_type() {
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        (
            "a.onu",
            "struct Secret { x: u32 }\npub fn get() -> Secret { return Secret { x: 1 }; }",
        ),
    ]);
    assert!(d.msg.contains("private type `Secret`"), "{}", d.to_json());
    // A private type inside a pub type is part of the layout: allowed, and in the interface.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a::{Outer, make};\n#[entry]\nfn main() -> u32 { let o = make(); return size(o); }\nfn size(o: Outer) -> u32 { return 1; }",
        ),
        (
            "a.onu",
            "struct Inner { x: u32 }\npub struct Outer { i: Inner }\npub fn make() -> Outer { return Outer { i: Inner { x: 1 } }; }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(p.interfaces["pkg::a"].support.len(), 1);
}

#[test]
fn capabilities_cross_module_boundaries() {
    // A `no_heap` module calls a function of a module without `no_heap`: rejected, naming
    // the callee's file and the attribute to add. The check reads the callee's interface,
    // not its body (candidate A has no heap construct without RFC-0007 collections), so the
    // callees here only touch a stack array.
    let d = err(&[
        (
            "main.onu",
            "use pkg::fw;\n#[entry]\nfn main() { fw::tick(); }",
        ),
        (
            "fw.onu",
            "#![cap(no_heap)]\nuse pkg::alloc::grow;\npub fn tick() {\n    grow();\n}",
        ),
        (
            "alloc.onu",
            "pub fn grow() { var a: [u32; 4] = [0; 4]; a[0] = 1; }",
        ),
    ]);
    assert_eq!(d.kind, "capability", "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("fw.onu", 4));
    assert_eq!(field(&d, "callee_file"), "alloc.onu");
    assert!(field(&d, "fix").contains("#![cap(no_heap)]"));
    // A -> B -> C: A and B are `no_heap`, C is not. The error is at B's call into C.
    let d = err(&[
        (
            "main.onu",
            "#![cap(no_heap)]\nuse pkg::b::mid;\n#[entry]\nfn main() { mid(); }",
        ),
        (
            "b.onu",
            "#![cap(no_heap)]\nuse pkg::c::alloc_one;\npub fn mid() { alloc_one(); }",
        ),
        (
            "c.onu",
            "pub fn alloc_one() { var a: [u32; 4] = [0; 4]; a[0] = 1; }",
        ),
    ]);
    assert_eq!(
        (d.kind, field(&d, "file")),
        ("capability", "b.onu"),
        "{}",
        d.to_json()
    );
    assert_eq!(field(&d, "callee_file"), "c.onu");
    // When B is not `no_heap`, A's call into B is the one rejected.
    let d = err(&[
        (
            "main.onu",
            "#![cap(no_heap)]\nuse pkg::b::mid;\n#[entry]\nfn main() { mid(); }",
        ),
        (
            "b.onu",
            "use pkg::c::alloc_one;\npub fn mid() { alloc_one(); }",
        ),
        (
            "c.onu",
            "pub fn alloc_one() { var a: [u32; 4] = [0; 4]; a[0] = 1; }",
        ),
    ]);
    assert_eq!(
        (field(&d, "file"), field(&d, "callee_file")),
        ("main.onu", "b.onu")
    );
    // `#![cap(no_heap)]` does not flow into other files: c stays without `no_heap`.
    let p = pkg(&[
        ("main.onu", "#![cap(no_heap)]\n#[entry]\nfn main() {}"),
        (
            "c.onu",
            "pub fn alloc_one() { var a: [u32; 4] = [0; 4]; a[0] = 1; }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    let f = |n: &str| p.module.fns.iter().find(|f| f.name == n).unwrap();
    assert!(f("@main").attrs.no_heap);
    assert!(!f("@pkg.c.alloc_one").attrs.no_heap);
    // A `gpu` function calling an imported non-`gpu` one.
    let d = err(&[
        (
            "main.onu",
            "use pkg::k::helper;\n#[cap(gpu)]\nfn kern(x: u32) -> u32 { return helper(x); }\n#[entry]\nfn main() {}",
        ),
        (
            "k.onu",
            "#![cap(no_heap)]\npub fn helper(x: u32) -> u32 { return x; }",
        ),
    ]);
    assert_eq!(
        (d.kind, field(&d, "cap")),
        ("capability", "gpu"),
        "{}",
        d.to_json()
    );
}

#[test]
fn ignored_imported_fallible_call_is_unused_result() {
    let d = err(&[
        (
            "main.onu",
            "use pkg::io::write;\n#[entry]\nfn main() {\n    write(1);\n}",
        ),
        (
            "io.onu",
            "pub enum IoError { Full }\npub fn write(x: u32) -> Result<u32, IoError> { if x > 9 { return Err(IoError::Full); } return Ok(x); }",
        ),
    ]);
    assert!(
        d.msg.contains("unused") || d.kind == "unused_result",
        "{}",
        d.to_json()
    );
    assert_eq!((field(&d, "file"), d.line), ("main.onu", 4));
}

#[test]
fn address_space_mismatch_across_modules() {
    // The interface keeps a pointer parameter's address space (RFC-0008 9.2, G2).
    let lib = "pub fn first(p: *shared u32) -> u32 { return 0; }";
    let d = err(&[
        (
            "main.onu",
            "use pkg::gpu_buf::first;\n#[entry]\nfn main() -> u32 {\n    var x = 0u32;\n    let p: *u32 = unsafe { addr_of(x) };\n    return first(p);\n}",
        ),
        ("gpu_buf.onu", lib),
    ]);
    assert_eq!(d.kind, "type", "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("main.onu", 6));
}

#[test]
fn extern_declared_twice_must_agree() {
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        (
            "a.onu",
            "extern fn output(v: u64);\npub fn f() { output(2); }",
        ),
    ]);
    assert!(d.msg.contains("declared differently"), "{}", d.to_json());
    // The same declaration in two files is one extern.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        (
            "a.onu",
            "extern fn output(v: u32);\npub fn f() { output(2); }",
        ),
    ])
    .unwrap();
    assert_eq!(p.module.externs.len(), 1);
}

#[test]
fn exports_keep_their_symbol() {
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::android::glue::on_create;\n#[entry]\nfn main() -> u32 { return on_create(2); }",
        ),
        (
            "android/glue.onu",
            "#[export(\"ANativeActivity_onCreate\")]\npub fn on_create(x: u32) -> u32 { return x + 1; }",
        ),
    ])
    .unwrap();
    let f = p
        .module
        .func("@ANativeActivity_onCreate")
        .expect("unmangled");
    assert_eq!(f.attrs.export.as_deref(), Some("ANativeActivity_onCreate"));
    assert_eq!(
        p.file_of("@ANativeActivity_onCreate"),
        Some("android/glue.onu")
    );
    // A single file may export too.
    let m = compile_with(
        "#[export(\"kernel_entry\")]\npub fn k(x: u32) -> u32 { return x; }\n#[entry]\nfn main() -> u32 { return k(4); }",
        Candidate::A,
    )
    .unwrap();
    assert!(m.func("@kernel_entry").is_some());
}

#[test]
fn export_collisions_are_rejected() {
    // Two exports of one symbol in different modules: both files named.
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        ("a.onu", "#[export(\"app_init\")]\npub fn init() {}"),
        ("b.onu", "#[export(\"app_init\")]\npub fn start() {}"),
    ]);
    assert!(d.msg.contains("exported twice"), "{}", d.to_json());
    assert!(d.msg.contains("a.onu") && d.msg.contains("b.onu"));
    // An export that names an extern or another item.
    let d = err(&[
        (
            "main.onu",
            "extern fn output(v: u32);\n#[entry]\nfn main() {}",
        ),
        ("a.onu", "#[export(\"output\")]\npub fn f(v: u32) {}"),
    ]);
    assert!(d.msg.contains("collides"), "{}", d.to_json());
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nfn helper() {}\n#[entry]\nfn main() { f(); helper(); }",
        ),
        ("a.onu", "#[export(\"helper\")]\npub fn f() {}"),
    ]);
    assert!(d.msg.contains("helper"), "{}", d.to_json());
    // Private exports and non-C-ABI signatures.
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        ("a.onu", "#[export(\"sym\")]\nfn f() {}"),
    ]);
    assert!(d.msg.contains("pub fn"), "{}", d.to_json());
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        (
            "a.onu",
            "pub struct P { x: u32 }\n#[export(\"sym\")]\npub fn f(p: P) {}",
        ),
    ]);
    // RFC-0011 4.1: a plain struct is not a boundary type.
    assert!(d.msg.contains("not a boundary type"), "{}", d.to_json());
}

#[test]
fn one_panic_strategy_per_image() {
    let d = err(&[
        (
            "main.onu",
            "#![panic(halt)]\nuse pkg::a::f;\n#[entry]\nfn main() { f(); }",
        ),
        ("a.onu", "#![panic(abort)]\npub fn f() {}"),
    ]);
    assert!(
        d.msg.contains("one panic strategy per image"),
        "{}",
        d.to_json()
    );
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 1));
    let p = pkg(&[
        (
            "main.onu",
            "#![panic(halt)]\nuse pkg::a::f;\n#[entry]\nfn main() { f(); }",
        ),
        ("a.onu", "pub fn f() {}"),
    ])
    .unwrap();
    assert_eq!(p.panic.as_deref(), Some("halt"));
}

#[test]
fn entry_only_in_main_onu() {
    // ADR-0006: the entry is in a program's root file, nowhere else.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a::f;\n#[entry]\nfn main() -> u32 { return f(); }",
        ),
        ("a.onu", "pub fn f() -> u32 { return 7; }"),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert!(p.module.func("@main").is_some());
    // In a submodule, with none in `main.onu`.
    let d = err(&[
        ("main.onu", "use pkg::a::f;\nfn helper() { f(); }"),
        ("a.onu", "pub fn f() {}\n#[entry]\nfn start() {}"),
    ]);
    assert!(
        d.msg
            .contains("allowed only in a program's root file `main.onu`"),
        "{}",
        d.to_json()
    );
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 3));
    assert_eq!(
        field(&d, "fix"),
        "move the `#[entry]` function to `main.onu`"
    );
    // In a submodule's inline module, next to one in `main.onu`.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::b::f;\n#[entry]\nfn main() { f(); }",
        ),
        (
            "a/b.onu",
            "pub fn f() {}\nmod inner {\n    #[entry]\n    fn start() {}\n}",
        ),
    ]);
    assert_eq!(
        (field(&d, "file"), d.line),
        ("a/b.onu", 4),
        "{}",
        d.to_json()
    );
    // A library root has none.
    let d = err(&[("lib.onu", "#[entry]\nfn main() {}")]);
    assert!(d.msg.contains("a library has no entry"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("lib.onu", 2));
    assert_eq!(
        field(&d, "fix"),
        "remove `#[entry]`: a library has no entry; a program's entry goes in its `main.onu`"
    );
    // Nor does any other module of a library.
    let d = err(&[
        ("lib.onu", "use pkg::a::f;\npub fn g() { f(); }"),
        ("a.onu", "pub fn f() {}\n#[entry]\nfn main() {}"),
    ]);
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 3), "{}", d.to_json());
    assert!(d.msg.contains("a library has no entry"), "{}", d.to_json());
    assert_eq!(
        field(&d, "fix"),
        "remove `#[entry]`: a library has no entry; a program's entry goes in its `main.onu`"
    );
    // An inline module of `main.onu` is still `main.onu` (inline modules are candidate C).
    let files = [("main.onu", "mod m {\n    #[entry]\n    fn main() {}\n}")]
        .map(|(f, s)| (f.to_string(), s.to_string()));
    compile_package(&files, Candidate::C).unwrap_or_else(|d| panic!("{}", d.to_json()));
}

#[test]
fn program_wide_uniqueness() {
    let d = err(&[(
        "main.onu",
        "#[entry]\nfn main() {}\n#[entry]\nfn start() {}",
    )]);
    assert!(d.msg.contains("second `#[entry]`"), "{}", d.to_json());
    let d = err(&[
        (
            "main.onu",
            "#[handler(interrupt(3))]\nfn isr() {}\n#[entry]\nfn main() {}",
        ),
        ("a.onu", "#[handler(interrupt(3))]\nfn isr() {}"),
    ]);
    assert!(d.msg.contains("interrupt 3"), "{}", d.to_json());
}

#[test]
fn e8_across_modules_names_the_file() {
    // `count` is touched by the interrupt handler in the root and by main code through
    // `dev::bump`, outside `critical`: the whole-program check (U3) sees both.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::dev;\n#[handler(interrupt(3))]\nfn isr() { dev::bump(); }\n#[entry]\nfn main() { dev::bump(); }",
        ),
        (
            "dev.onu",
            "global var count: u32 = 0;\npub fn bump() { count = count + 1; }",
        ),
    ])
    .unwrap();
    let ds = p.check().unwrap_err();
    let d = ds.iter().find(|d| d.msg.contains("E8")).expect("E8");
    assert_eq!(field(d, "file"), "dev.onu");
}

#[test]
fn package_root_rules() {
    let d = err(&[("a.onu", "pub fn f() {}")]);
    assert!(d.msg.contains("root file"), "{}", d.to_json());
    let d = err(&[("main.onu", "#[entry]\nfn main() {}"), ("lib.onu", "")]);
    assert!(d.msg.contains("not both"), "{}", d.to_json());
    let d = err(&[("main.onu", "#[entry]\nfn main() {}"), ("my-mod.onu", "")]);
    assert!(d.msg.contains("cannot name a module"), "{}", d.to_json());
    // A single-file program cannot `use`.
    let d = compile_with("use pkg::a::f;\n#[entry]\nfn main() {}", Candidate::A).unwrap_err();
    assert!(d.msg.contains("package"), "{}", d.to_json());
}

/// RFC-0008 U2: a module is checked against its imports' interfaces only.
#[test]
fn separate_checking_by_interface() {
    let main = "use pkg::util::{double, Pair};\n#[entry]\nfn main() -> u32 { let p = Pair { a: 1, b: 2 }; return double(p.a + p.b); }";
    let util_v1 = "pub struct Pair { a: u32, b: u32 }\nfn helper(x: u32) -> u32 { return x + x; }\npub fn double(x: u32) -> u32 { return helper(x); }";
    // Same interface: the body changed, lines moved, a private helper was rewritten.
    let util_v2 = "pub struct Pair { a: u32, b: u32 }\n\n// moved down\nfn helper(x: u32) -> u32 { return x * 2; }\npub fn double(x: u32) -> u32 {\n    let y = helper(x);\n    return y;\n}";
    // Same interface again, but the body does not even type-check.
    let util_bad = "pub struct Pair { a: u32, b: u32 }\nfn helper(x: u32) -> u32 { return x; }\npub fn double(x: u32) -> u32 { return true; }";
    // A different interface: `double` now takes a u64.
    let util_v3 = "pub struct Pair { a: u32, b: u32 }\nfn helper(x: u32) -> u32 { return x; }\npub fn double(x: u64) -> u32 { return 0; }";

    let check_root = |util: &str| {
        let files = vec![
            ("main.onu".to_string(), main.to_string()),
            ("util.onu".to_string(), util.to_string()),
        ];
        let p = Parsed::new(&files, Candidate::A).unwrap();
        assert_eq!(p.order().unwrap(), ["pkg::util", "pkg"]);
        let items = p.resolve("pkg::util", &BTreeMap::new()).unwrap();
        let iface = p.interface_of("pkg::util", &items).unwrap();
        let util_check = p
            .check_items("pkg::util", &items, &BTreeMap::new())
            .map(|_| ());
        let ifaces = BTreeMap::from([("pkg::util".to_string(), iface.clone())]);
        // The root is resolved and checked with the interface map only.
        let root = p
            .resolve("pkg", &ifaces)
            .and_then(|items| p.check_items("pkg", &items, &ifaces));
        (iface, util_check, root)
    };
    let (i1, c1, r1) = check_root(util_v1);
    let (i2, c2, r2) = check_root(util_v2);
    let (ib, cb, rb) = check_root(util_bad);
    let (i3, _, r3) = check_root(util_v3);
    assert!(c1.is_ok() && c2.is_ok());
    assert!(cb.is_err(), "the broken body fails its own module's check");
    assert_eq!(i1, i2);
    assert_eq!(i1, ib);
    let r1 = r1.unwrap();
    assert_eq!(
        r1,
        r2.unwrap(),
        "same interface, same result for the dependent"
    );
    assert_eq!(
        r1,
        rb.unwrap(),
        "the dependent's check never reads the body"
    );
    assert_ne!(i1, i3);
    assert!(
        r3.is_err(),
        "an interface change does change the dependent's result"
    );
}

fn run_u32(p: &Package) -> u64 {
    let mut vm = Machine::new(&p.module, TaskHost::new(vec![])).unwrap();
    match vm.run_entry().unwrap() {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

/// Review of #75: dependencies come from what a path names, not from its longest module
/// prefix, so a `use` group, a submodule import and a typo make no false cycle.
#[test]
fn no_false_import_cycles() {
    // (n1) `use pkg::{a, b};` imports two modules, not the root.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::x;\n#[entry]\nfn main() -> u32 { return x::sum(); }",
        ),
        (
            "x.onu",
            "use pkg::{a, b};\npub fn sum() -> u32 { return a::one() + b::two(); }",
        ),
        ("a.onu", "pub fn one() -> u32 { return 1; }"),
        ("b.onu", "pub fn two() -> u32 { return 2; }"),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(run_u32(&p), 3);
    // (n4) `use pkg::a::{b}` names the submodule `a/b.onu`, not `a.onu`.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a;\n#[entry]\nfn main() -> u32 { return a::f(); }",
        ),
        (
            "a.onu",
            "use pkg::x;\npub fn f() -> u32 { return x::g() + 1; }",
        ),
        (
            "x.onu",
            "use pkg::a::{b};\npub fn g() -> u32 { return b::h(); }",
        ),
        ("a/b.onu", "pub fn h() -> u32 { return 40; }"),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(run_u32(&p), 41);
    // A full path to a submodule item in code is the same.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a;\n#[entry]\nfn main() -> u32 { return a::f(); }",
        ),
        ("a.onu", "use pkg::x;\npub fn f() -> u32 { return x::g(); }"),
        ("x.onu", "pub fn g() -> u32 { return pkg::a::b::h(); }"),
        ("a/b.onu", "pub fn h() -> u32 { return 7; }"),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(run_u32(&p), 7);
    // (ty1, ty2) A misspelt module is "no module" with candidates, never a cycle through the
    // root.
    let lexer = ("lexer.onu", "pub fn next() -> u32 { return 1; }");
    for (x, line) in [
        (
            "use pkg::lexr;\npub fn g() -> u32 { return lexr::next(); }",
            1,
        ),
        (
            "use pkg::lexr::next;\npub fn g() -> u32 { return next(); }",
            1,
        ),
        ("pub fn g() -> u32 {\n return pkg::lexr::next(); }", 2),
    ] {
        let d = err(&[
            (
                "main.onu",
                "use pkg::x;\n#[entry]\nfn main() -> u32 { return x::g(); }",
            ),
            ("x.onu", x),
            lexer,
        ]);
        assert!(d.msg.contains("no module `pkg::lexr`"), "{}", d.to_json());
        assert!(!d.msg.contains("cycle"), "{}", d.to_json());
        assert_eq!((field(&d, "file"), d.line), ("x.onu", line));
        assert!(
            field(&d, "candidates").contains("pkg::lexer"),
            "{}",
            d.to_json()
        );
    }
    // A real cycle through the root is still one.
    let d = err(&[
        (
            "main.onu",
            "use pkg::x;\npub fn r() {}\n#[entry]\nfn main() { x::g(); }",
        ),
        ("x.onu", "use pkg::r;\npub fn g() { r(); }"),
    ]);
    assert!(d.msg.contains("import cycle"), "{}", d.to_json());
}

/// Review of #75: two declarations of one extern agree on parameter types, return type and
/// capabilities; parameter names do not matter, and a capability that comes from the file's
/// `#![cap(no_heap)]` is reported as such, with the fix.
#[test]
fn extern_declarations_compare_types_and_capabilities() {
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        (
            "a.onu",
            "extern fn output(x: u32);\npub fn f() { output(2); }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(p.module.externs.len(), 1);
    // The type difference reads as source types.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        ("a.onu", "extern fn output(v: *shared u32);\npub fn f() {}"),
    ]);
    assert!(
        d.msg.contains("`(u32)`") && d.msg.contains("`(*shared u32)`"),
        "{}",
        d.msg
    );
    // Identical text, but one file is `#![cap(no_heap)]`: the message says why.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        (
            "a.onu",
            "#![cap(no_heap)]\nextern fn output(v: u32);\npub fn f() { output(2); }",
        ),
    ]);
    assert!(d.msg.contains("`no_heap` in a.onu"), "{}", d.msg);
    assert!(d.msg.contains("#![cap(no_heap)]"), "{}", d.msg);
    assert!(field(&d, "fix").contains("`#[cap(no_heap)]` on the declaration in main.onu"));
    // ... and that fix works.
    pkg(&[
        (
            "main.onu",
            "use pkg::a::f;\n#[cap(no_heap)]\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        (
            "a.onu",
            "#![cap(no_heap)]\nextern fn output(v: u32);\npub fn f() { output(2); }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// Review of #75: a root item keeps its name in IR and an extern is not namespaced, so a root
/// `fn input_len` and another module's `extern fn input_len` are one symbol: a module error
/// naming both files, not a link error without one.
#[test]
fn extern_and_root_item_of_one_name() {
    let d = err(&[
        (
            "main.onu",
            "use pkg::io::len;\nfn input_len() -> u32 { return 0; }\n#[entry]\nfn main() -> u32 { return len() + input_len(); }",
        ),
        (
            "io.onu",
            "extern fn input_len() -> u32;\npub fn len() -> u32 { return input_len(); }",
        ),
    ]);
    assert_eq!(d.kind, "module", "{}", d.to_json());
    assert!(d.msg.contains("one symbol"), "{}", d.msg);
    assert_eq!((field(&d, "file"), d.line), ("io.onu", 1));
    assert_eq!(
        (field(&d, "other_file"), field(&d, "other_line")),
        ("main.onu", "2")
    );
    // A private item of another module is mangled and does not collide.
    pkg(&[
        (
            "main.onu",
            "use pkg::io::len;\nextern fn input_len() -> u32;\n#[entry]\nfn main() -> u32 { return len() + input_len(); }",
        ),
        (
            "io.onu",
            "fn input_len() -> u32 { return 0; }\npub fn len() -> u32 { return input_len(); }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
}

/// Review of #75: a `pub` item named like a built-in in a module that is not imported does
/// not hide the built-in. Lookup is locals, items, imports, then built-ins; a module's
/// check does not depend on modules it does not import.
#[test]
fn builtins_are_not_hidden_by_unimported_items() {
    let main = "fn gen(w: Waker) -> u32 { return w.gen; }\n#[entry]\nfn main() -> u32 {\n    var x = 0u32;\n    let p: *u32 = unsafe { addr_of(x) };\n    return gen(Waker { slot: 0, gen: 5 });\n}";
    let a = "pub fn addr_of(x: u32) -> u32 { return x; }\npub struct Waker { a: u8 }\npub fn gen() -> u32 { return 1; }";
    let p = pkg(&[("main.onu", main), ("a.onu", a)]).unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(run_u32(&p), 5);
    // An imported module's items are reached through its name only.
    let p = pkg(&[
        (
            "main.onu",
            &format!(
                "use pkg::a;\n{}",
                main.replace("return gen(", "return a::gen() + gen(")
            ),
        ),
        ("a.onu", a),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(run_u32(&p), 6);
    // A name that really is missing still says which `use` brings it in.
    let d = err(&[
        (
            "main.onu",
            "#[entry]\nfn main() -> u32 {\n return triple(2); }",
        ),
        ("util.onu", "pub fn triple(x: u32) -> u32 { return x * 3; }"),
    ]);
    assert!(d.msg.contains("not in scope"), "{}", d.to_json());
    assert_eq!(d.line, 3);
    assert_eq!(field(&d, "candidates"), "use pkg::util::triple;");
    // Root items are not visible to a module that reaches the root only through another
    // module: `x` imports `b`, `b` imports the root's `pub fn helper`, and `x` calls
    // `helper` without importing it.
    let d = err(&[
        (
            "main.onu",
            "pub fn helper() -> u32 { return 1; }\n#[entry]\nfn main() -> u32 { return 0; }",
        ),
        (
            "b.onu",
            "use pkg::helper;\npub fn g() -> u32 { return helper(); }",
        ),
        (
            "x.onu",
            "use pkg::b;\npub fn f() -> u32 {\n return b::g() + helper(); }",
        ),
    ]);
    assert!(d.msg.contains("not in scope"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("x.onu", 3));
}

/// Review of #75: `pkg` names the package in every path, so it is not an item or an import.
#[test]
fn pkg_is_reserved() {
    for (main, line) in [
        ("#[entry]\nfn main() {}\nfn pkg() {}", 3),
        ("struct pkg { x: u32 }\n#[entry]\nfn main() {}", 1),
        ("#[entry]\nfn main() {}\nmod m {\n fn pkg() {} }", 4),
        ("use pkg::a as pkg;\n#[entry]\nfn main() {}", 1),
        ("use pkg::a::{f as pkg};\n#[entry]\nfn main() {}", 1),
    ] {
        let d = err(&[("main.onu", main), ("a.onu", "pub fn f() {}")]);
        assert!(d.msg.contains("`pkg`"), "{main}: {}", d.to_json());
        assert_eq!(d.line, line, "{main}: {}", d.to_json());
    }
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        ("a.onu", "pub const pkg: u32 = 1;"),
    ]);
    assert!(d.msg.contains("`pkg` cannot name"), "{}", d.to_json());
    assert_eq!(field(&d, "file"), "a.onu");
}

/// Review of #75: runtime symbols are reserved for exports, export collisions carry real
/// lines, and diagnostics print source types and paths, not Rust `Debug` or IR names.
#[test]
fn export_rules_and_source_names_in_diagnostics() {
    for sym in ["_start", "systick", "divmod64u", "dec"] {
        let d = err(&[
            ("main.onu", "#[entry]\nfn main() {}"),
            ("a.onu", &format!("\n#[export(\"{sym}\")]\npub fn f() {{}}")),
        ]);
        assert!(d.msg.contains("reserved"), "{sym}: {}", d.to_json());
        assert_eq!((field(&d, "file"), d.line), ("a.onu", 3));
    }
    // Collisions: the line of the export and of the other declaration.
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        ("a.onu", "\n#[export(\"app_init\")]\npub fn init() {}"),
        ("b.onu", "#[export(\"app_init\")]\npub fn start() {}"),
    ]);
    assert_eq!((field(&d, "file"), d.line), ("b.onu", 2));
    assert_eq!(
        (field(&d, "other_file"), field(&d, "other_line")),
        ("a.onu", "3")
    );
    let d = err(&[
        (
            "main.onu",
            "#[entry]\nfn main() {}\nextern fn output(v: u32);",
        ),
        ("a.onu", "\n\n#[export(\"output\")]\npub fn f(v: u32) {}"),
    ]);
    assert!(
        d.msg.contains("collides with `extern fn output`"),
        "{}",
        d.msg
    );
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 4));
    assert_eq!(
        (field(&d, "other_file"), field(&d, "other_line")),
        ("main.onu", "3")
    );
    // Found while checking the importing module: the line of its colliding item.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\n#[entry]\nfn main() { f(); helper(); }\nfn helper() {}",
        ),
        ("a.onu", "#[export(\"helper\")]\npub fn f() {}"),
    ]);
    assert!(d.msg.contains("helper"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("main.onu", 4));
    // C-ABI errors print the type as written.
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        (
            "a.onu",
            "pub struct P { x: u32 }\n#[export(\"sym\")]\npub fn f(p: P) {}",
        ),
    ]);
    assert!(d.msg.contains("`pkg::a::P`"), "{}", d.msg);
    assert!(!d.msg.contains("Named"), "{}", d.msg);
    let d = err(&[
        ("main.onu", "#[entry]\nfn main() {}"),
        ("a.onu", "#[export(\"sym\")]\npub fn f(p: &u32) {}"),
    ]);
    assert!(d.msg.contains("`&u32`"), "{}", d.msg);
    // A capability error names the callee by path.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::alloc;\n#[cap(no_heap)]\nfn g() { alloc(); }\n#[entry]\nfn main() { g(); }",
        ),
        ("a.onu", "pub fn alloc() {}"),
    ]);
    assert!(d.msg.contains("calls `pkg::a::alloc`"), "{}", d.msg);
    // A type error in a dependent names the type by path, not by IR name.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::mk;\n#[entry]\nfn main() -> u32 { let x: u32 = mk(); return x; }",
        ),
        (
            "a.onu",
            "pub struct S { x: u32 }\npub fn mk() -> S { return S { x: 1 }; }",
        ),
    ]);
    assert!(
        !d.msg.contains("pkg.a") && d.msg.contains("pkg::a::S"),
        "{}",
        d.msg
    );
}

/// Review of #75: `load_dir` never follows symbolic links, so a package cannot read files
/// outside its directory or loop.
#[cfg(unix)]
#[test]
fn load_dir_does_not_follow_symlinks() {
    use onuri_interp::front::modules::load_dir;
    use std::os::unix::fs::symlink;
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("modules_symlinks");
    let _ = std::fs::remove_dir_all(&base);
    let pkg_dir = base.join("pkg");
    let outside = base.join("outside");
    std::fs::create_dir_all(pkg_dir.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(pkg_dir.join("main.onu"), "#[entry]\nfn main() {}").unwrap();
    std::fs::write(pkg_dir.join("sub/a.onu"), "pub fn f() {}").unwrap();
    std::fs::write(outside.join("secret.onu"), "pub fn s() {}").unwrap();
    // A plain package loads.
    let files = load_dir(&pkg_dir).unwrap();
    let names: Vec<&str> = files.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(names, ["main.onu", "sub/a.onu"]);
    // A link to a directory (here a loop back to the root) is an error, not a walk.
    symlink(&pkg_dir, pkg_dir.join("sub/loop")).unwrap();
    let d = load_dir(&pkg_dir).unwrap_err();
    assert!(d.msg.contains("symbolic link"), "{}", d.to_json());
    assert_eq!(field(&d, "file"), "sub/loop");
    std::fs::remove_file(pkg_dir.join("sub/loop")).unwrap();
    // A linked `.onu` file outside the package is an error too.
    symlink(outside.join("secret.onu"), pkg_dir.join("secret.onu")).unwrap();
    let d = compile_dir(&pkg_dir, Candidate::A).unwrap_err();
    assert!(d.msg.contains("symbolic link"), "{}", d.to_json());
    assert_eq!(field(&d, "file"), "secret.onu");
    std::fs::remove_file(pkg_dir.join("secret.onu")).unwrap();
    // Any other link is ignored.
    symlink(outside.join("notes.txt"), pkg_dir.join("notes.txt")).unwrap();
    assert_eq!(load_dir(&pkg_dir).unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&base);
}

/// Second review of #75: an export, root item or extern named like a built-in function
/// would be lowered as the built-in at every call (`c::f(x)` as `addr_of(x)`), so the name
/// is rejected; a mangled item of another module may still take it.
#[test]
fn builtin_names_are_not_symbols() {
    let main = "use pkg::c;\n#[entry]\nfn main() -> u32 {\n var x = [0u32; 4];\n let p: *u32 = unsafe { c::f(x[1]) };\n return 0; }";
    let d = err(&[
        ("main.onu", main),
        (
            "c.onu",
            "global var SINK: u32 = 0;\n#[export(\"addr_of\")]\npub fn f(v: u32) -> *u32 {\n SINK = v;\n return unsafe { addr_of(SINK) }; }",
        ),
    ]);
    assert_eq!(d.kind, "module", "{}", d.to_json());
    assert!(d.msg.contains("built-in"), "{}", d.msg);
    assert_eq!((field(&d, "file"), d.line), ("c.onu", 3));
    assert_eq!(
        field(&d, "builtins"),
        "addr_of, export_addr, jnix_register, jnix_trap, jnix_env_call"
    );
    // A root function and an extern keep their names in IR too.
    let d = err(&[(
        "main.onu",
        "fn addr_of(x: u32) -> u32 { return x; }\n#[entry]\nfn main() -> u32 { return addr_of(1); }",
    )]);
    assert!(d.msg.contains("built-in"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("main.onu", 1));
    let d = err(&[
        ("main.onu", "use pkg::a::g;\n#[entry]\nfn main() { g(); }"),
        ("a.onu", "\nextern fn addr_of(x: u32);\npub fn g() {}"),
    ]);
    assert!(d.msg.contains("built-in"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("a.onu", 2));
    // So does a single file.
    let d = compile_with(
        "fn addr_of(x: u32) -> u32 { return x; }\n#[entry]\nfn main() -> u32 { return addr_of(1); }",
        Candidate::A,
    )
    .unwrap_err();
    assert!(d.msg.contains("built-in"), "{}", d.to_json());
}

/// Second review of #75: the root's types keep their bare names in IR, but a module that
/// reaches the root only through other modules does not see them without `use` (directly
/// or transitively); their layouts still reach its check.
#[test]
fn root_types_need_an_import() {
    // The root imports nothing (a module that imports it cannot be imported by it).
    let main = "struct Q { y: u32 }\npub struct P { q: Q }\npub enum E { A, B }\npub fn mkp() -> P { return P { q: Q { y: 3 } }; }\n#[entry]\nfn main() -> u32 { return 0; }";
    let b = "use pkg::{P, E, mkp};\npub fn mk() -> P { return mkp(); }\npub fn get(p: P) -> u32 { return p.q.y; }\npub fn k() -> u32 { return 1; }";
    let c = "use pkg::b;\npub fn g() -> u32 { return b::k(); }";
    for (a, what) in [
        (
            "use pkg::b;\npub fn f() -> u32 {\n let p: P = b::mk(); return b::get(p); }",
            "P",
        ),
        (
            "use pkg::c;\npub fn f() -> u32 {\n return c::g(); }\nfn h(p: P) {}",
            "P",
        ),
        (
            "use pkg::b;\npub fn f() -> u32 {\n let e = E::B; return b::k(); }",
            "E",
        ),
        (
            "use pkg::c;\npub fn f() -> u32 {\n let e = E::B; return c::g(); }",
            "E",
        ),
        (
            "use pkg::b;\npub fn f() -> u32 {\n let q = Q { y: 2 }; return q.y + b::k(); }",
            "Q",
        ),
        (
            "use pkg::b;\npub fn f(p: P) -> u32 {\n return b::k(); }",
            "P",
        ),
    ] {
        let d = err(&[("main.onu", main), ("a.onu", a), ("b.onu", b), ("c.onu", c)]);
        assert!(d.msg.contains(&format!("`{what}`")), "{a}: {}", d.to_json());
        assert_eq!(field(&d, "file"), "a.onu", "{a}: {}", d.to_json());
        if what != "Q" {
            assert!(d.msg.contains("not in scope"), "{a}: {}", d.to_json());
            assert_eq!(field(&d, "candidates"), format!("use pkg::{what};"));
        }
    }
    // Layouts of the root's types (a private field type too) still reach the check.
    let a = "use pkg::b;\npub fn f() -> u32 { let p = b::mk(); return b::get(p); }";
    let p = pkg(&[("main.onu", main), ("a.onu", a), ("b.onu", b), ("c.onu", c)])
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    assert!(p.module.func("@pkg.a.f").is_some());
    // ... and an import makes them nameable.
    let a = "use pkg::b;\nuse pkg::{P, E};\npub fn f() -> u32 { let p: P = b::mk(); let e = E::B; match e { E::A => { return 0; } E::B => { return b::get(p); } } }";
    let p = pkg(&[("main.onu", main), ("a.onu", a), ("b.onu", b), ("c.onu", c)])
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    assert!(p.module.func("@pkg.a.f").is_some());
}

/// Second review of #75: two exports of one symbol imported by one module report the
/// collision with both files, not a lowering error of the importing module.
#[test]
fn export_collision_seen_by_one_importer() {
    let d = err(&[
        (
            "main.onu",
            "use pkg::c;\nuse pkg::d;\n#[entry]\nfn main() -> u32 { return c::f() + d::f(); }",
        ),
        (
            "c.onu",
            "#[export(\"zz\")]\npub fn f() -> u32 { return 1; }",
        ),
        (
            "d.onu",
            "\n#[export(\"zz\")]\npub fn f() -> u32 { return 2; }",
        ),
    ]);
    assert!(d.msg.contains("exported twice"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("d.onu", 3));
    assert_eq!(
        (field(&d, "other_file"), field(&d, "other_line")),
        ("c.onu", "2")
    );
}

/// Second review of #75: diagnostics wording.
#[test]
fn extern_fix_and_path_diagnostics() {
    // The fix is a declaration one can paste.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32, w: u32);\n#[entry]\nfn main() { f(); output(1, 2); }",
        ),
        ("a.onu", "extern fn output(v: u64);\npub fn f() {}"),
    ]);
    let fix = field(&d, "fix");
    let decl = fix.split('`').nth(1).unwrap();
    assert!(
        decl == "extern fn output(v: u32, w: u32);" || decl == "extern fn output(v: u64);",
        "{fix}"
    );
    compile_with(&format!("{decl}\n#[entry]\nfn main() {{}}"), Candidate::A)
        .unwrap_or_else(|d| panic!("{decl}: {}", d.to_json()));
    // An explicit `#[cap(no_heap)]` reads as such.
    let d = err(&[
        (
            "main.onu",
            "use pkg::a::f;\nextern fn output(v: u32);\n#[entry]\nfn main() { f(); output(1); }",
        ),
        (
            "a.onu",
            "#[cap(no_heap)]\nextern fn output(v: u32);\npub fn f() { output(2); }",
        ),
    ]);
    assert!(
        d.msg
            .contains("declared `#[cap(no_heap)]` in a.onu and not in main.onu"),
        "{}",
        d.msg
    );
    // A `use` path through an item says the item is not a module, with no candidates.
    let d = err(&[
        ("main.onu", "use pkg::a::b::h::z;\n#[entry]\nfn main() {}"),
        ("a/b.onu", "pub fn h() -> u32 { return 1; }"),
    ]);
    assert!(
        d.msg.contains("`pkg::a::b::h` is not a module"),
        "{}",
        d.to_json()
    );
    assert!(!d.to_json().contains("candidates"), "{}", d.to_json());
}

/// Third review of #75: lowering supplies the built-in `Waker` only when no item of the
/// program has that name. A root type keeps its bare name in IR, so a module that does not
/// import it was checked against the built-in (`slot: u32`) but ran with the root's struct
/// (W3: check passed, then an overflow trap; W1: a link error without a file). A root type
/// cannot take the name; a submodule's type and a single file's type still can.
#[test]
fn root_type_cannot_take_a_builtin_type_name() {
    let app_w1 = "use pkg::k;\nextern fn output(v: u32);\n#[entry]\nfn main() { let w = Waker { slot: 300, gen: 1 }; output(w.slot + k()); }";
    let main_w1 = "pub struct Waker { slot: u8, gen: u64 }\npub fn k() -> u32 { return 1; }";
    let app_w3 = "use pkg::k;\nextern fn output(v: u32);\n#[entry]\nfn main() { let w = Waker { slot: 200, gen: 1 }; let s = w.slot + 100; output(k()); output(s as u32); }";
    let main_w3 = "\npub struct Waker { gen: u64, slot: u8 }\npub fn k() -> u32 { return 1; }";
    for (main, app, line) in [(main_w1, app_w1, 1), (main_w3, app_w3, 2)] {
        let d = err(&[("main.onu", main), ("app.onu", app)]);
        assert_eq!(d.kind, "module", "{}", d.to_json());
        assert!(
            d.msg.contains("`Waker` is the name of a built-in type"),
            "{}",
            d.msg
        );
        assert_eq!((field(&d, "file"), d.line), ("main.onu", line));
        assert_eq!(field(&d, "builtins"), "Waker");
    }
    // A private root type or an enum is rejected as well.
    for t in ["struct Waker { a: u8 }", "enum Waker { A }"] {
        let d = err(&[(
            "main.onu",
            &format!("{t}\n#[entry]\nfn main() -> u32 {{ return 0; }}"),
        )]);
        assert!(d.msg.contains("built-in type"), "{t}: {}", d.to_json());
    }
    // A submodule's `Waker` is mangled: the bare name elsewhere is still the built-in.
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::a;\nextern fn output(v: u32);\n#[entry]\nfn main() { let w = Waker { slot: 300, gen: 7 }; output(w.slot + w.gen + a::k()); }",
        ),
        (
            "a.onu",
            "pub struct Waker { slot: u8 }\npub fn k() -> u32 { let w = Waker { slot: 2 }; return w.slot as u32; }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    assert_eq!(outputs(&p.module, &[]), vec![309]);
    // A single file has one namespace: its own `Waker` replaces the built-in for both the
    // check and the run, so it stays allowed.
    let m = compile_with(
        "extern fn output(v: u32);\nstruct Waker { slot: u8 }\n#[entry]\nfn main() { let w = Waker { slot: 200 }; output(w.slot as u32); }",
        Candidate::A,
    )
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    assert_eq!(outputs(&m, &[]), vec![200]);
}

/// Third review of #75: a pattern or path that names an unimported root enum (`E::B`) gets
/// the "not in scope; import it" hint like a bare `E`.
#[test]
fn unimported_enum_path_gets_the_import_hint() {
    let d = err(&[
        (
            "main.onu",
            "pub enum E { A, B(u32) }\npub fn mke() -> E { return E::B(6); }",
        ),
        (
            "app.onu",
            "use pkg::mke;\nextern fn output(v: u32);\n// `#[entry]` is only in `main.onu` (ADR-0006), and `main.onu` cannot import this\npub fn run() { match mke() { E::B(v) => { output(v); } E::A => { output(0); } } }",
        ),
    ]);
    assert!(d.msg.contains("`E` is not in scope"), "{}", d.to_json());
    assert_eq!((field(&d, "file"), d.line), ("app.onu", 4));
    assert_eq!(field(&d, "candidates"), "use pkg::E;");
}

/// RFC-0007 collections in module interfaces: a `pub fn` may take and return std collection
/// types across modules.
#[test]
fn std_collections_cross_module_boundaries() {
    let p = pkg(&[
        (
            "main.onu",
            "use pkg::bag;\nextern fn output(v: u32);\n#[entry] fn main() { var v: Vec<u32> = bag::make(3); v.push(9); output(bag::total(&v)); }",
        ),
        (
            "bag.onu",
            "pub fn make(n: u32) -> Vec<u32> { var v: Vec<u32> = Vec::new(); for i in 0..n { v.push(i + 1); } return v; }\npub fn total(v: &Vec<u32>) -> u32 { var s = 0u32; for i in 0..v.len() { s += v[i]; } return s; }",
        ),
    ])
    .unwrap_or_else(|d| panic!("{}", d.to_json()));
    p.check().unwrap_or_else(|ds| panic!("{}", ds[0].to_json()));
    assert_eq!(outputs(&p.module, &[]), vec![1 + 2 + 3 + 9]);
}
