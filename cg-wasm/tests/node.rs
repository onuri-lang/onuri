//! Hand-built modules on Node.js: each passes `WebAssembly.validate`, is
//! instantiated and its exports are called (add, factorial, memory, tables,
//! imports), and one small module per W10 feature validates and runs on the
//! local Node.js LTS. Skipped, with a message, only if Node.js is missing.
//! Each test prints `cg-wasm node <name>: PASS` when it ran (ADR-0010
//! decision 7: a CI job greps for the pass line, so a skip cannot pass).

mod common;

use Instr::*;
use NumOp::*;
use cg_wasm::*;

fn ty(params: &[ValType], results: &[ValType]) -> FuncType {
    FuncType::new(params, results)
}

use ValType::{F64, I32, I64};
const XR: ValType = ValType::EXTERNREF;

/// Writes the modules and a test script with `body`, runs it, and checks
/// that every module validated and the script finished.
fn run(name: &str, modules: &[(&str, &Module)], body: &str) {
    let dir = common::work_dir(name);
    let mut js = String::from(
        "import {readFileSync} from \"node:fs\";\nimport assert from \"node:assert/strict\";\n\
         const load = n => { const b = readFileSync(new URL(n + \".wasm\", import.meta.url)); \
         assert.ok(WebAssembly.validate(b), n + \": WebAssembly.validate\"); return b; };\n",
    );
    for (n, m) in modules {
        assert!(!m.has_start(), "{n}: W2, no start function");
        std::fs::write(dir.join(format!("{n}.wasm")), m.encode().unwrap()).unwrap();
        js.push_str(&format!("const {n}_bytes = load(\"{n}\");\n"));
    }
    js.push_str(body);
    js.push_str("\nconsole.log(\"DONE\");\n");
    std::fs::write(dir.join("t.mjs"), js).unwrap();
    match common::run(&dir, "t.mjs") {
        None => common::skip(&format!("cg-wasm node {name}")),
        Some(out) => {
            assert!(out.trim_end().ends_with("DONE"), "{out}");
            print!("{out}");
            println!("cg-wasm node {name}: PASS");
        }
    }
}

#[test]
fn add() {
    let mut m = Module::new();
    let f = m
        .define(ty(&[I32, I32], &[I32]), |f| {
            f.ops([LocalGet(0), LocalGet(1), Num(I32Add)])
        })
        .unwrap();
    m.export("add", ExportKind::Func(f)).unwrap();
    run(
        "add",
        &[("add", &m)],
        r#"
const { instance } = await WebAssembly.instantiate(add_bytes);
const { add } = instance.exports;
assert.equal(add(2, 3), 5);
assert.equal(add(2147483647, 1), -2147483648); // i32 wraps
"#,
    );
}

#[test]
fn factorial() {
    let mut m = Module::new();
    // recursive: if n <= 1 { 1 } else { n * fac(n - 1) }
    let fac = m.declare_func(ty(&[I64], &[I64])).unwrap();
    let body = {
        let mut f = m.func(fac).unwrap();
        f.ops([LocalGet(0), I64Const(1), Num(I64LeS)]).unwrap();
        f.if_(BlockType::Value(I64)).unwrap();
        f.op(I64Const(1)).unwrap();
        f.else_().unwrap();
        f.ops([LocalGet(0), LocalGet(0), I64Const(1), Num(I64Sub)])
            .unwrap();
        f.call(fac).unwrap();
        f.op(Num(I64Mul)).unwrap();
        f.end().unwrap();
        f.finish().unwrap()
    };
    m.set_body(body).unwrap();
    // iterative, with block/loop/br_if/br
    let fac_loop = m
        .define(ty(&[I64], &[I64]), |f| {
            let n = f.param(0);
            let acc = f.local(I64);
            f.op(I64Const(1))?;
            f.local_set(acc)?;
            let done = f.block(BlockType::Empty)?;
            let top = f.loop_(BlockType::Empty)?;
            f.local_get(n)?;
            f.op(I64Const(1))?;
            f.op(Num(I64LeS))?;
            f.br_if(done)?;
            f.ops([LocalGet(acc.0), LocalGet(n.0), Num(I64Mul), LocalSet(acc.0)])?;
            f.ops([LocalGet(n.0), I64Const(1), Num(I64Sub), LocalSet(n.0)])?;
            f.br(top)?;
            f.end()?;
            f.end()?;
            f.local_get(acc)
        })
        .unwrap();
    m.export("fac", ExportKind::Func(fac)).unwrap();
    m.export("fac_loop", ExportKind::Func(fac_loop)).unwrap();
    m.name_func(fac, "fac");
    m.name_func(fac_loop, "fac_loop");
    m.set_module_name("factorial");
    run(
        "factorial",
        &[("fac", &m)],
        r#"
const mod = new WebAssembly.Module(fac_bytes);
assert.equal(WebAssembly.Module.customSections(mod, "name").length, 1);
const { fac, fac_loop } = (await WebAssembly.instantiate(mod)).exports;
assert.equal(fac(0n), 1n);
assert.equal(fac(5n), 120n);
// 20! is past 2^53: exact only as a BigInt (W5)
assert.equal(fac(20n), 2432902008176640000n);
assert.equal(fac_loop(20n), 2432902008176640000n);
assert.equal(fac_loop(1n), 1n);
assert.throws(() => fac(5), TypeError); // a Number is not a BigInt
"#,
    );
}

#[test]
fn memory() {
    let mut m = Module::new();
    m.add_memory(MemoryType {
        limits: Limits::new(1, Some(2)),
    })
    .unwrap();
    m.add_data(DataSegment {
        mode: DataMode::Active {
            offset: ConstExpr::I32(16),
        },
        bytes: b"hello".to_vec(),
    })
    .unwrap();
    let passive = m
        .add_data(DataSegment {
            mode: DataMode::Passive,
            bytes: vec![1, 2, 3, 4],
        })
        .unwrap();
    let byte = MemArg::new(0, 0);
    // sum(p, n): adds n bytes from p
    let sum = m
        .define(ty(&[I32, I32], &[I32]), |f| {
            let (p, n) = (f.param(0), f.param(1));
            let acc = f.local(I32);
            let done = f.block(BlockType::Empty)?;
            let top = f.loop_(BlockType::Empty)?;
            f.ops([LocalGet(n.0), Num(I32Eqz)])?;
            f.br_if(done)?;
            f.ops([
                LocalGet(acc.0),
                LocalGet(p.0),
                Load(LoadOp::I32_8U, byte),
                Num(I32Add),
                LocalSet(acc.0),
            ])?;
            f.ops([LocalGet(p.0), I32Const(1), Num(I32Add), LocalSet(p.0)])?;
            f.ops([LocalGet(n.0), I32Const(1), Num(I32Sub), LocalSet(n.0)])?;
            f.br(top)?;
            f.end()?;
            f.end()?;
            f.local_get(acc)
        })
        .unwrap();
    let fill = m
        .define(ty(&[I32, I32, I32], &[]), |f| {
            f.ops([LocalGet(0), LocalGet(1), LocalGet(2), MemoryFill])
        })
        .unwrap();
    let copy = m
        .define(ty(&[I32, I32, I32], &[]), |f| {
            f.ops([LocalGet(0), LocalGet(1), LocalGet(2), MemoryCopy])
        })
        .unwrap();
    let init = m
        .define(ty(&[I32], &[]), |f| {
            f.ops([
                LocalGet(0),
                I32Const(0),
                I32Const(4),
                MemoryInit(passive.0),
                DataDrop(passive.0),
            ])
        })
        .unwrap();
    let grow = m
        .define(ty(&[], &[I32]), |f| f.ops([I32Const(1), MemoryGrow]))
        .unwrap();
    let size = m.define(ty(&[], &[I32]), |f| f.op(MemorySize)).unwrap();
    let put64 = m
        .define(ty(&[I32, I64], &[]), |f| {
            f.ops([
                LocalGet(0),
                LocalGet(1),
                Store(StoreOp::I64, MemArg::new(3, 8)),
            ])
        })
        .unwrap();
    let get32s = m
        .define(ty(&[I32], &[I64]), |f| {
            f.ops([LocalGet(0), Load(LoadOp::I64_32S, MemArg::new(2, 8))])
        })
        .unwrap();
    m.export("memory", ExportKind::Memory).unwrap();
    for (n, f) in [
        ("sum", sum),
        ("fill", fill),
        ("copy", copy),
        ("init", init),
        ("grow", grow),
        ("size", size),
        ("put64", put64),
        ("get32s", get32s),
    ] {
        m.export(n, ExportKind::Func(f)).unwrap();
    }
    let fs = m.features();
    assert!(fs.contains(&Feature::BulkMemory), "{fs:?}");
    let b = m.encode().unwrap();
    assert!(
        b.windows(3).any(|w| w == [0x0c, 0x01, 0x02]),
        "data count section: 2 segments"
    );
    run(
        "memory",
        &[("mem", &m)],
        r#"
const e = (await WebAssembly.instantiate(mem_bytes)).instance.exports;
const bytes = () => new Uint8Array(e.memory.buffer);
assert.equal(new TextDecoder().decode(bytes().slice(16, 21)), "hello");
assert.equal(e.sum(16, 5), 104 + 101 + 108 + 108 + 111);
e.fill(100, 7, 3);
assert.deepEqual([...bytes().slice(99, 104)], [0, 7, 7, 7, 0]);
e.copy(200, 16, 5);
assert.equal(new TextDecoder().decode(bytes().slice(200, 205)), "hello");
e.init(300);
assert.deepEqual([...bytes().slice(300, 304)], [1, 2, 3, 4]);
assert.throws(() => e.init(300), WebAssembly.RuntimeError); // dropped segment
e.put64(0, -2n);
assert.equal(e.get32s(0), -2n);
e.put64(0, 0xffffffffn);
assert.equal(e.get32s(0), -1n);
assert.equal(e.size(), 1);
assert.equal(e.grow(), 1);
assert.equal(e.memory.buffer.byteLength, 2 * 65536);
assert.equal(e.grow(), -1); // maximum 2 pages
assert.throws(() => e.sum(2 * 65536 - 1, 2), WebAssembly.RuntimeError);
"#,
    );
}

#[test]
fn tables() {
    let mut m = Module::new();
    let unary = ty(&[I32], &[I32]);
    let funcs = m
        .add_table(TableType {
            elem: RefType::FuncRef,
            limits: Limits::new(2, None),
        })
        .unwrap();
    let handles = m
        .add_table(TableType {
            elem: RefType::ExternRef,
            limits: Limits::new(1, None),
        })
        .unwrap();
    let double = m
        .define(unary.clone(), |f| {
            f.ops([LocalGet(0), I32Const(2), Num(I32Mul)])
        })
        .unwrap();
    let square = m
        .define(unary.clone(), |f| {
            f.ops([LocalGet(0), LocalGet(0), Num(I32Mul)])
        })
        .unwrap();
    m.add_elem(ElemSegment {
        mode: ElemMode::Active {
            table: funcs,
            offset: ConstExpr::I32(0),
        },
        funcs: vec![double, square],
    })
    .unwrap();
    let ut = m.add_type(unary).unwrap();
    let h = handles.0;
    let apply = m
        .define(ty(&[I32, I32], &[I32]), |f| {
            f.ops([
                LocalGet(1),
                LocalGet(0),
                CallIndirect {
                    ty: ut.0,
                    table: funcs.0,
                },
            ])
        })
        .unwrap();
    let put = m
        .define(ty(&[I32, XR], &[]), |f| {
            f.ops([LocalGet(0), LocalGet(1), TableSet(h)])
        })
        .unwrap();
    let get = m
        .define(ty(&[I32], &[XR]), |f| f.ops([LocalGet(0), TableGet(h)]))
        .unwrap();
    let grow = m
        .define(ty(&[XR, I32], &[I32]), |f| {
            f.ops([LocalGet(0), LocalGet(1), TableGrow(h)])
        })
        .unwrap();
    let size = m.define(ty(&[], &[I32]), |f| f.op(TableSize(h))).unwrap();
    let fill = m
        .define(ty(&[I32, XR, I32], &[]), |f| {
            f.ops([LocalGet(0), LocalGet(1), LocalGet(2), TableFill(h)])
        })
        .unwrap();
    let is_null = m
        .define(ty(&[I32], &[I32]), |f| {
            f.ops([LocalGet(0), TableGet(h), RefIsNull])
        })
        .unwrap();
    let pick = m
        .define(ty(&[XR, XR, I32], &[XR]), |f| {
            f.ops([LocalGet(0), LocalGet(1), LocalGet(2), Select(Some(XR))])
        })
        .unwrap();
    let fref = m
        .define(ty(&[], &[ValType::FUNCREF]), |f| f.op(RefFunc(double.0)))
        .unwrap();
    for (n, f) in [
        ("apply", apply),
        ("put", put),
        ("get", get),
        ("grow", grow),
        ("size", size),
        ("fill", fill),
        ("is_null", is_null),
        ("pick", pick),
        ("fref", fref),
    ] {
        m.export(n, ExportKind::Func(f)).unwrap();
    }
    assert!(m.features().contains(&Feature::ReferenceTypes));
    run(
        "tables",
        &[("tab", &m)],
        r#"
const e = (await WebAssembly.instantiate(tab_bytes)).instance.exports;
assert.equal(e.apply(0, 21), 42);
assert.equal(e.apply(1, 7), 49);
assert.throws(() => e.apply(2, 1), WebAssembly.RuntimeError); // out of the table
const node = { tag: "span" };
assert.equal(e.size(), 1);
assert.equal(e.is_null(0), 1);
e.put(0, node);
assert.equal(e.get(0), node); // the same JS object comes back
assert.equal(e.is_null(0), 0);
assert.equal(e.grow("x", 3), 1); // old size
assert.equal(e.size(), 4);
assert.equal(e.get(3), "x");
e.fill(1, null, 3);
assert.equal(e.is_null(3), 1);
assert.equal(e.get(0), node);
assert.equal(e.pick(node, "b", 1), node);
assert.equal(e.pick(node, "b", 0), "b");
assert.equal(e.pick(undefined, 1n, 1), undefined);
assert.equal(e.fref()(21), 42);
"#,
    );
}

#[test]
fn imports() {
    let mut m = Module::new();
    let log = m.import_func("js", "log", ty(&[I32], &[])).unwrap();
    let twice = m.import_func("js", "twice", ty(&[I64], &[I64])).unwrap();
    let counter = m
        .import_global(
            "js",
            "counter",
            GlobalType {
                val: I32,
                mutable: true,
            },
        )
        .unwrap();
    let base = m
        .import_global(
            "js",
            "base",
            GlobalType {
                val: I32,
                mutable: false,
            },
        )
        .unwrap();
    let own = m
        .add_global(
            GlobalType {
                val: I32,
                mutable: false,
            },
            ConstExpr::GlobalGet(base),
        )
        .unwrap();
    let g64 = m
        .add_global(
            GlobalType {
                val: I64,
                mutable: true,
            },
            ConstExpr::I64(i64::MIN),
        )
        .unwrap();
    let run_f = m
        .define(ty(&[I32], &[I64]), |f| {
            f.local_get(f.param(0))?;
            f.call(log)?;
            f.global_get(counter)?;
            f.ops([I32Const(1), Num(I32Add)])?;
            f.global_set(counter)?;
            f.ops([LocalGet(0), Num(I64ExtendI32S)])?;
            f.call(twice)
        })
        .unwrap();
    // classify(i): br_table over 0, 1, 2 and a default
    let classify = m
        .define(ty(&[I32], &[I32]), |f| {
            let out = f.block(BlockType::Empty)?;
            let dflt = f.block(BlockType::Empty)?;
            let c2 = f.block(BlockType::Empty)?;
            let c1 = f.block(BlockType::Empty)?;
            let c0 = f.block(BlockType::Empty)?;
            f.local_get(f.param(0))?;
            f.br_table(&[c0, c1, c2], dflt)?;
            for v in [10, 20, 30] {
                f.end()?;
                f.op(I32Const(v))?;
                f.op(Return)?;
            }
            f.end()?;
            f.op(I32Const(99))?;
            f.op(Return)?;
            f.end()?;
            let _ = out;
            f.op(Unreachable)
        })
        .unwrap();
    let get_own = m.define(ty(&[], &[I32]), |f| f.global_get(own)).unwrap();
    m.export("run", ExportKind::Func(run_f)).unwrap();
    m.export("classify", ExportKind::Func(classify)).unwrap();
    m.export("own", ExportKind::Func(get_own)).unwrap();
    m.export("g64", ExportKind::Global(g64)).unwrap();
    let fs = m.features();
    assert!(
        fs.contains(&Feature::MutableGlobals) && fs.contains(&Feature::BigIntIntegration),
        "{fs:?}"
    );
    run(
        "imports",
        &[("imp", &m)],
        r#"
const logged = [];
const counter = new WebAssembly.Global({ value: "i32", mutable: true }, 0);
const base = new WebAssembly.Global({ value: "i32" }, 5);
const js = { log: x => logged.push(x), twice: v => v * 2n, counter, base };
const e = (await WebAssembly.instantiate(imp_bytes, { js })).instance.exports;
// W2: instantiation called no import
assert.deepEqual(logged, []);
assert.equal(e.run(21), 42n);
assert.equal(e.run(-4), -8n);
assert.deepEqual(logged, [21, -4]);
assert.equal(counter.value, 2);
assert.deepEqual([0, 1, 2, 3, -1].map(e.classify), [10, 20, 30, 99, 99]);
assert.equal(e.own(), 5);
assert.equal(e.g64.value, -9223372036854775808n);
e.g64.value = 2n ** 63n - 1n;
assert.equal(e.g64.value, 9223372036854775807n);
"#,
    );
}

/// One small module per W10 feature; each validates and runs. Prints the
/// Node.js and V8 versions next to the list.
#[test]
fn w10_features() {
    let mut mods: Vec<(&str, Module)> = Vec::new();

    let mut m = Module::new();
    let f = m
        .define(ty(&[I32, I32], &[I32]), |f| {
            f.ops([LocalGet(0), LocalGet(1), Num(I32Sub)])
        })
        .unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().is_empty());
    mods.push(("mvp", m));

    let mut m = Module::new();
    let g = m
        .import_global(
            "js",
            "g",
            GlobalType {
                val: I32,
                mutable: true,
            },
        )
        .unwrap();
    let f = m.define(ty(&[], &[I32]), |f| f.global_get(g)).unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().contains(&Feature::MutableGlobals));
    mods.push(("mutable_globals", m));

    let mut m = Module::new();
    let f = m
        .define(ty(&[I32], &[I32]), |f| {
            f.ops([LocalGet(0), Num(I32Extend8S)])
        })
        .unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().contains(&Feature::SignExt));
    mods.push(("sign_ext", m));

    let mut m = Module::new();
    let f = m
        .define(ty(&[F64], &[I32]), |f| {
            f.ops([LocalGet(0), Num(I32TruncSatF64S)])
        })
        .unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().contains(&Feature::SatFloatToInt));
    mods.push(("sat_float_to_int", m));

    let mut m = Module::new();
    m.add_memory(MemoryType {
        limits: Limits::new(1, None),
    })
    .unwrap();
    let f = m
        .define(ty(&[], &[I32]), |f| {
            f.ops([
                I32Const(0),
                I32Const(9),
                I32Const(4),
                MemoryFill,
                I32Const(3),
            ])?;
            f.op(Load(LoadOp::I32_8U, MemArg::new(0, 0)))
        })
        .unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().contains(&Feature::BulkMemory));
    mods.push(("bulk_memory", m));

    let mut m = Module::new();
    let t = m
        .add_table(TableType {
            elem: RefType::ExternRef,
            limits: Limits::new(0, None),
        })
        .unwrap();
    let f = m
        .define(ty(&[XR], &[I32]), |f| {
            f.ops([LocalGet(0), I32Const(2), TableGrow(t.0)])
        })
        .unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().contains(&Feature::ReferenceTypes));
    mods.push(("reference_types", m));

    let mut m = Module::new();
    let f = m
        .define(ty(&[I64], &[I64]), |f| f.local_get(f.param(0)))
        .unwrap();
    m.export("f", ExportKind::Func(f)).unwrap();
    assert!(m.features().contains(&Feature::BigIntIntegration));
    mods.push(("bigint", m));

    // every listed feature has a probe
    let probed: Vec<Feature> = mods
        .iter()
        .flat_map(|(_, m)| m.features())
        .chain([Feature::Mvp])
        .collect();
    for info in FEATURES {
        assert!(
            probed.contains(&info.feature),
            "no probe for {:?}",
            info.feature
        );
    }

    let refs: Vec<(&str, &Module)> = mods.iter().map(|(n, m)| (*n, m)).collect();
    run(
        "w10_features",
        &refs,
        r#"
console.log(`node ${process.versions.node} (LTS: ${process.release.lts ?? "no"}), v8 ${process.versions.v8}`);
const inst = async (b, imp) => (await WebAssembly.instantiate(b, imp)).instance.exports.f;
assert.equal((await inst(mvp_bytes))(5, 7), -2);
const g = new WebAssembly.Global({ value: "i32", mutable: true }, 7);
assert.equal((await inst(mutable_globals_bytes, { js: { g } }))(), 7);
assert.equal((await inst(sign_ext_bytes))(0x80), -128);
const sat = await inst(sat_float_to_int_bytes);
assert.equal(sat(NaN), 0);
assert.equal(sat(1e10), 2147483647);
assert.equal(sat(-1e10), -2147483648);
assert.equal((await inst(bulk_memory_bytes))(), 9);
assert.equal((await inst(reference_types_bytes))({}), 0);
assert.equal((await inst(bigint_bytes))(2n ** 63n - 1n), 2n ** 63n - 1n);
// validate is meaningful: a corrupted module fails it
const bad = Uint8Array.from(mvp_bytes); bad[bad.length - 2] = 0xff;
assert.equal(WebAssembly.validate(bad), false);
console.log("features: mvp mutable_globals sign_ext sat_float_to_int bulk_memory reference_types bigint");
"#,
    );
}

/// Modules at the V8 limits the writer enforces (W10) validate on Node.js;
/// one past each limit the writer refuses (`builder.rs`), and so does V8.
#[test]
fn v8_limits_at_the_edge() {
    use cg_wasm::module::limits;
    let mut m = Module::new();
    m.add_table(TableType {
        elem: RefType::ExternRef,
        limits: Limits::new(0, Some(limits::TABLE_SIZE)),
    })
    .unwrap();
    m.add_memory(MemoryType {
        limits: Limits::new(0, Some(limits::MEMORY_PAGES)),
    })
    .unwrap();
    m.define(ty(&vec![I32; limits::PARAMS], &[]), |f| {
        for _ in limits::PARAMS..limits::LOCALS {
            f.local(I64);
        }
        Ok(())
    })
    .unwrap();
    run(
        "v8_limits",
        &[("edge", &m)],
        r#"
// a table of 10,000,000 externrefs as its minimum would allocate; the
// maximum is checked here, and instantiation is not needed
new WebAssembly.Module(edge_bytes);
"#,
    );
}
