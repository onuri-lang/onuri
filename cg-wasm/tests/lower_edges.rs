//! Edge cases of the IR -> Wasm lowering found in the review of #129:
//! zero-size stack slots, the boundary rules for pointers, the shim
//! binding kinds, the memory export, reserved export names, the locals
//! limit, and functions long enough to overflow a recursive emitter.
//! Prints `cg-wasm node lower_edges: PASS` when Node.js ran its programs.

mod common;

use std::fmt::Write as _;

use cg_wasm::lower::{Lowered, MEMORY_EXPORT, Options, UNSUPPORTED, lower};
use cg_wasm::shim::{ImportParam, JsOp, JsType, ShimImport};
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::ir::Module;

const IO: &str = "onuri.ir 0\nextern fn @input_len() -> u32\nextern fn @input(u32) -> u32\nextern fn @output(u32) -> unit\n";

fn ir(src: &str) -> Module {
    onuri_interp::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

fn rejected(m: &Module) -> String {
    match lower(m, &Options::default()) {
        Ok(_) => panic!("lowered"),
        Err(d) => {
            assert_eq!(d.kind, UNSUPPORTED, "{}", d.to_json());
            d.msg
        }
    }
}

/// Runs `_start` of each module on Node.js with the TaskHost imports and
/// no input; gives each one's outputs (`None` without Node.js).
fn run_all(name: &str, mods: &[&Lowered]) -> Option<Vec<Vec<u32>>> {
    let dir = common::work_dir(name);
    let mut js = String::from(
        "import {readFileSync} from \"node:fs\";\nconst run = f => { const out = []; \
         const b = readFileSync(new URL(f, import.meta.url)); \
         if (!WebAssembly.validate(b)) throw new Error(f + \": invalid\"); \
         new WebAssembly.Instance(new WebAssembly.Module(b), {js: {input_len: () => 0, \
         input: () => { throw new Error(\"input\"); }, output: v => out.push(v >>> 0)}}).exports._start(); \
         return out; };\n",
    );
    for (i, l) in mods.iter().enumerate() {
        std::fs::write(dir.join(format!("m{i}.wasm")), &l.wasm).unwrap();
        let _ = writeln!(js, "console.log(\"O \" + run(\"m{i}.wasm\").join(\",\"));");
    }
    js.push_str("console.log(\"DONE\");\n");
    std::fs::write(dir.join("t.mjs"), js).unwrap();
    let out = common::run(&dir, "t.mjs")?;
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    Some(
        out.lines()
            .filter_map(|l| l.strip_prefix("O "))
            .map(|l| {
                l.split(',')
                    .filter(|s| !s.is_empty())
                    .map(|v| v.parse().unwrap())
                    .collect()
            })
            .collect(),
    )
}

#[test]
fn zero_size_stack_slots_and_runs() {
    // A zero-size slot alone (no frame), and next to a real one at the
    // frame's end.
    let alone = ir(&format!(
        "{IO}entry\nfn @main() -> unit {{\n^entry:\n    %a = stack.alloc [u32; 0]\n    %z = const u32 7\n    call_extern @output(%z)\n    ret\n}}\n"
    ));
    let mixed = ir(&format!(
        "{IO}entry\nfn @main() -> unit {{\n^entry:\n    %b = stack.alloc u32\n    %a = stack.alloc [u32; 0]\n    %z = const u32 9\n    store %b, %z\n    %v = load %b\n    call_extern @output(%v)\n    ret\n}}\n"
    ));
    // From source: a reference to an empty struct.
    let src = "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\nstruct E { }\nfn take(e: &E) -> u32 { return 5; }\n#[entry]\nfn main() {\n    let e = E { };\n    output(take(&e));\n}\n";
    let empty = compile_with(src, Candidate::A).unwrap();
    let ls: Vec<Lowered> = [&alone, &mixed, &empty]
        .iter()
        .map(|m| lower(m, &Options::default()).unwrap())
        .collect();
    let refs: Vec<&Lowered> = ls.iter().collect();
    let Some(outs) = run_all("lower_edges", &refs) else {
        common::skip("cg-wasm node lower_edges");
        return;
    };
    assert_eq!(outs, [vec![7], vec![9], vec![5]]);
    println!("cg-wasm node lower_edges: PASS");
}

#[test]
fn pointers_at_the_import_boundary() {
    // A pointer result could point into rodata, which the program would
    // then write.
    let res = ir(&format!(
        "{IO}extern fn @getp(u32) -> ptr<u32, private>\nentry\nfn @main() -> unit {{\n^entry:\n    %z = const u32 0\n    %p = call_extern @getp(%z)\n    %v = const u32 5\n    store %p, %v\n    ret\n}}\n"
    ));
    assert!(rejected(&res).contains("pointer result"));
    // A pointer parameter alone is not a text or bytes pair.
    let lone = ir(&format!(
        "{IO}extern fn @put(ptr<u32, private>) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n    %p = stack.alloc u32\n    call_extern @put(%p)\n    ret\n}}\n"
    ));
    assert!(rejected(&lone).contains("(pointer, 32-bit length) pair"));
    let wide = ir(&format!(
        "{IO}extern fn @put(ptr<u8, private>, u64) -> unit\nentry\nfn @main() -> unit {{\n^entry:\n    %p = stack.alloc u8\n    %n = const u64 1\n    call_extern @put(%p, %n)\n    ret\n}}\n"
    ));
    assert!(rejected(&wide).contains("(pointer, 32-bit length) pair"));
}

fn binding(params: Vec<ImportParam>, result: Option<JsType>) -> ShimImport {
    ShimImport {
        wasm_name: "say".into(),
        op: JsOp::Call("console.log".into()),
        params,
        result,
    }
}

#[test]
fn shim_bindings_match_by_kind_and_memory_is_exported_only_for_pairs() {
    let pair = ir(&format!(
        "{IO}extern fn @say(ptr<u8, private>, u32) -> unit\nrodata @s: [u8; 2] = b\"hi\"\nentry\nfn @main() -> unit {{\n^entry:\n    %p = global.addr @s\n    %z = const u32 0\n    %q = elem.addr %p, %z\n    %n = const u32 2\n    call_extern @say(%q, %n)\n    ret\n}}\n"
    ));
    let l = lower(&pair, &Options::default()).unwrap();
    assert!(l.exports_memory);
    assert!(
        l.shim_spec(&[binding(vec![ImportParam::Str], None)])
            .is_ok()
    );
    assert!(
        l.shim_spec(&[binding(vec![ImportParam::Bytes], None)])
            .is_ok()
    );
    // Same Wasm type (i32, i32), other kinds: rejected.
    let two = vec![ImportParam::Val(JsType::I32), ImportParam::Val(JsType::U32)];
    assert!(l.shim_spec(&[binding(two, None)]).is_err());

    let scalar = ir(&format!(
        "{IO}extern fn @say(i32) -> unit\nglobal @g: u32 = 1\nentry\nfn @main() -> unit {{\n^entry:\n    %p = global.addr @g\n    %v = load %p\n    %w = zext.i32 %v\n    call_extern @say(%w)\n    ret\n}}\n"
    ));
    let l = lower(&scalar, &Options::default()).unwrap();
    assert!(!l.exports_memory, "no import reads memory");
    assert!(
        l.shim_spec(&[binding(vec![ImportParam::Val(JsType::I32)], None)])
            .is_ok()
    );
    // u32 and i32 are both an i32 in Wasm, but not the same JS type.
    assert!(
        l.shim_spec(&[binding(vec![ImportParam::Val(JsType::U32)], None)])
            .is_err()
    );
    assert!(
        l.shim_spec(&[binding(
            vec![ImportParam::Val(JsType::I32)],
            Some(JsType::I32)
        )])
        .is_err()
    );
}

#[test]
fn reserved_export_names_and_the_locals_limit() {
    let mem = ir(&format!(
        "{IO}export(\"{MEMORY_EXPORT}\")\nfn @{MEMORY_EXPORT}() -> u32 {{\n^entry:\n    %v = const u32 3\n    ret %v\n}}\n"
    ));
    assert!(rejected(&mem).contains("memory export"));
    let start = ir(&format!(
        "{IO}export(\"_start\")\nfn @_start() -> unit {{\n^entry:\n    ret\n}}\nentry\nfn @main() -> unit {{\n^entry:\n    ret\n}}\n"
    ));
    assert!(rejected(&start).contains("`entry` function is exported as"));
    let mut big = format!("{IO}entry\nfn @main() -> unit {{\n^entry:\n");
    for i in 0..50_001 {
        let _ = writeln!(big, "    %v{i} = const u32 {i}");
    }
    big.push_str("    ret\n}\n");
    assert!(rejected(&ir(&big)).contains("Wasm locals"));
}

/// A 50,000-block chain (each block dominating the next) and 20,000
/// diamonds in a row: the emitter must not recurse once per block.
#[test]
fn long_dominator_chains() {
    let mut chain = format!("{IO}entry\nfn @main() -> unit {{\n^entry:\n    br ^b0\n");
    for i in 0..50_000 {
        let _ = writeln!(chain, "^b{i}:\n    br ^b{}", i + 1);
    }
    chain.push_str("^b50000:\n    %v = const u32 1\n    call_extern @output(%v)\n    ret\n}\n");
    let mut dia = format!(
        "{IO}entry\nfn @main() -> unit {{\n^entry:\n    %n = call_extern @input_len()\n    %z = const u32 0\n    %c = eq %n, %z\n    br ^m0\n"
    );
    for i in 0..20_000 {
        let _ = writeln!(
            dia,
            "^m{i}:\n    cond_br %c, ^l{i}, ^r{i}\n^l{i}:\n    br ^m{j}\n^r{i}:\n    br ^m{j}",
            j = i + 1
        );
    }
    dia.push_str("^m20000:\n    %v = const u32 2\n    call_extern @output(%v)\n    ret\n}\n");
    let ms = [ir(&chain), ir(&dia)];
    // The lowering runs on a thread with a small stack: no recursion per block.
    let ls: Vec<Lowered> = std::thread::scope(|s| {
        ms.iter()
            .map(|m| {
                std::thread::Builder::new()
                    .stack_size(256 * 1024)
                    .spawn_scoped(s, || lower(m, &Options::default()).unwrap())
                    .unwrap()
                    .join()
                    .unwrap()
            })
            .collect()
    });
    let refs: Vec<&Lowered> = ls.iter().collect();
    let Some(outs) = run_all("long_chains", &refs) else {
        common::skip("cg-wasm node long_chains");
        return;
    };
    assert_eq!(outs, [vec![1], vec![2]]);
    println!("cg-wasm node long_chains: PASS");
}

/// RFC-0011 section 8, Web step 4 comes after the Web gate: until then every function-pointer
/// form is `unsupported_wasm`, naming it, including a `fnptr` type only in a signature.
#[test]
fn function_pointers_are_unsupported_wasm() {
    let cases = [
        ("func.addr", "    %p = func.addr @g\n    ret"),
        (
            "call_indirect",
            "    %s = stack.alloc fnptr<() -> unit>\n    %q = load %s\n    call_indirect %q()\n    ret",
        ),
        (
            "fnptr.null",
            "    %p = fnptr.null fnptr<() -> unit>\n    ret",
        ),
        ("fnptr", "    %p = stack.alloc fnptr<() -> unit>\n    ret"),
        ("fnptr", "    ret"),
    ];
    for (inst, body) in cases {
        let g = if body == "    ret" {
            "fn @g(%f: fnptr<() -> unit>) -> unit {\n^entry:\n    ret\n}\n"
        } else {
            "fn @g() -> unit {\n^entry:\n    ret\n}\n"
        };
        let src = format!("onuri.ir 0\n{g}entry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n");
        let m = ir(&src);
        let Err(d) = lower(&m, &Options::default()) else {
            panic!("lowered, but must fail:\n{src}");
        };
        assert_eq!(d.kind, UNSUPPORTED, "{}", d.to_json());
        assert!(
            d.extra.contains(&("inst", inst.to_string())),
            "{inst}: {}",
            d.to_json()
        );
    }
}

/// RFC-0011 section 4.5: on Wasm the one import module is `js`. An `import("lib", "sym")`
/// that names a C library is refused, also when nothing calls it; it is never bound to a JS
/// function that happens to have the symbol's name.
#[test]
fn a_c_library_import_is_unsupported_wasm() {
    for body in ["    %t = call_extern @now()\n    ret", "    ret"] {
        let src = format!(
            "onuri.ir 0\nimport(\"libc.so\", \"now\")\nextern fn @now() -> u64\nentry\nfn @main() -> unit {{\n^entry:\n{body}\n}}\n"
        );
        let m = ir(&src);
        let Err(d) = lower(&m, &Options::default()) else {
            panic!("lowered, but must fail:\n{src}");
        };
        assert_eq!(d.kind, UNSUPPORTED, "{}", d.to_json());
        assert!(
            d.extra.contains(&("inst", "import".to_string())) && d.msg.contains("libc.so"),
            "{}",
            d.to_json()
        );
    }
}

/// #168: a function and an extern of the same name (a source `fn rand_seed` next to the `Map`
/// seed import). `call_extern` reaches the `js.rand_seed` import with its `u64` type and `call`
/// the function with its `u32` one; outputs `0` (the seed stored and reloaded) and `7`.
#[test]
fn a_function_and_an_extern_may_share_a_name() {
    let m = ir("onuri.ir 0
extern fn @output(u32) -> unit
extern fn @rand_seed() -> u64
fn @rand_seed(%x: u32) -> u32 {
^entry:
    %one = const u32 1
    %r = add.wrap %x, %one
    ret %r
}
entry
fn @main() -> unit {
^entry:
    %p = stack.alloc u64
    %q = stack.alloc u32
    %s = call_extern @rand_seed()
    store %p, %s
    %t = load %p
    %d = sub.wrap %t, %s
    %d32 = trunc.u32 %d
    call_extern @output(%d32)
    %six = const u32 6
    %l = call @rand_seed(%six)
    store %q, %l
    %v = load %q
    call_extern @output(%v)
    ret
}
");
    let l = lower(&m, &Options::default()).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let names: Vec<&str> = l.imports.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["output", "rand_seed"]);
    let dir = common::work_dir("same_name");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(
        dir.join("t.mjs"),
        "import {readFileSync} from \"node:fs\";\nconst out = [];\n\
         const b = readFileSync(new URL(\"m.wasm\", import.meta.url));\n\
         new WebAssembly.Instance(new WebAssembly.Module(b), {js: {output: v => out.push(v >>> 0), \
         rand_seed: () => 0x0123456789abcdefn}}).exports._start();\n\
         console.log(\"O \" + out.join(\",\"));\n",
    )
    .unwrap();
    match common::run(&dir, "t.mjs") {
        Some(out) => assert_eq!(out.trim(), "O 0,7"),
        None => common::skip("a_function_and_an_extern_may_share_a_name"),
    }
}

/// #190 item 6 (review of #194): an import declared to return `bool` that gives a value other
/// than 0 or 1 traps (`js_bad_value`). The call used to take any non-zero value as `true`:
/// `@input_len() -> bool` with two inputs printed [0] where the interpreter stops with an
/// error, as it does for any host result that is not of the declared type.
#[test]
fn a_bool_import_result_is_zero_or_one() {
    let m = ir(
        "onuri.ir 0\nextern fn @flag() -> bool\nextern fn @output(u32) -> unit\nentry\nfn @main() -> unit {\n^entry:\n    %b = call_extern @flag()\n    %n = not %b\n    %z = zext.u32 %n\n    call_extern @output(%z)\n    ret\n}\n",
    );
    let l = lower(&m, &Options::default()).unwrap();
    let dir = common::work_dir("bool_import");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    let js = "import {readFileSync} from \"node:fs\";\n\
        const mod = new WebAssembly.Module(readFileSync(new URL(\"m.wasm\", import.meta.url)));\n\
        for (const v of [0, 1, true, 2, -1, 256]) {\n  const out = [];\n  let end = \"ok\";\n  \
        try { new WebAssembly.Instance(mod, {js: {flag: () => v, output: x => out.push(x >>> 0)}}).exports._start(); }\n  \
        catch (e) { end = e instanceof WebAssembly.RuntimeError ? \"trap\" : \"other \" + e; }\n  \
        console.log(`O ${String(v)} ${end} [${out.join(\",\")}]`);\n}\nconsole.log(\"DONE\");\n";
    std::fs::write(dir.join("t.mjs"), js).unwrap();
    let Some(out) = common::run(&dir, "t.mjs") else {
        return common::skip("cg-wasm node bool_import");
    };
    let got: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("O ")).collect();
    assert_eq!(
        got,
        [
            "0 ok [1]",
            "1 ok [0]",
            "true ok [0]",
            "2 trap []",
            "-1 trap []",
            "256 trap []"
        ],
        "{out}"
    );
    println!("cg-wasm node bool_import: PASS");
}
