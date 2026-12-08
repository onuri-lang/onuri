//! RFC-0007: std collections and allocators (ADR-0005: A1 + F3 + R2 + G-b), through the v0
//! frontend (candidate A).

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};
use onuri_interp::ir::{Module, Op};

fn module(src: &str) -> Module {
    compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()))
}

/// Runs `src`: (result, heap operations).
fn run(src: &str) -> Result<(u64, u64), onuri_interp::Diag> {
    let m = compile_with(src, Candidate::A)?;
    check(&m).map_err(|e| e[0].clone())?;
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    match vm.run_entry()? {
        Outcome::Returned(Val::Int { v, .. }) => Ok((v, vm.stats.heap_ops)),
        o => panic!("{o:?}"),
    }
}

fn ret(src: &str) -> u64 {
    run(src).unwrap_or_else(|d| panic!("{}", d.to_json())).0
}

fn err(src: &str) -> onuri_interp::Diag {
    match compile_with(src, Candidate::A) {
        Ok(m) => check(&m).unwrap_err()[0].clone(),
        Err(d) => d,
    }
}

fn trap(src: &str) -> String {
    let d = run(src).unwrap_err();
    assert_eq!(d.kind, "trap", "{}", d.to_json());
    d.msg
}

fn main_u32(body: &str) -> String {
    format!("#[entry] fn main() -> u32 {{ {body} }}")
}

#[test]
fn vec_basics() {
    assert_eq!(
        ret(&main_u32(
            "var v: Vec<u32> = Vec::new();
             for i in 0u32..10 { v.push(i * i); }
             let n = v.len();
             v[2] = 100;
             var s = 0u32; for i in 0..v.len() { s += v[i]; }
             return n * 10000 + s;"
        )),
        10 * 10000 + (0..10).map(|i| i * i).sum::<u64>() - 4 + 100
    );
}

#[test]
fn vec_methods() {
    let src = main_u32(
        "var v: Vec<u32> = Vec::with_capacity(2);
         let c0 = v.capacity();
         for i in 1u32..=6 { v.push(i); }          // 1 2 3 4 5 6
         v.insert(0, 9);                            // 9 1 2 3 4 5 6
         let r = v.remove(2);                       // 9 1 3 4 5 6, r = 2
         let w = v.swap_remove(1);                  // 9 6 3 4 5, w = 1
         v.truncate(4);                             // 9 6 3 4
         var got = 0u32;
         match v.get(3) { Some(x) => { got = x; } None => { } }
         match v.get(4) { Some(_) => { got = 0; } None => { } }
         var last = 0u32;
         if let Some(x) = v.pop() { last = x; }     // 9 6 3
         for i in 0..v.len() { v[i] += 1; }         // 10 7 4
         let t = total(&v);
         let n = v.len();
         v.clear();
         return c0 * 100000000 + r * 10000000 + w * 1000000 + got * 100000 + last * 10000 + t * 10 + n + v.len();",
    );
    let src = format!(
        "fn total(xs: &Vec<u32>) -> u32 {{ var s = 0u32; for i in 0..xs.len() {{ s += xs[i]; }} return s; }}\n{src}"
    );
    // `with_capacity(2)` rounds up to the minimum of 4.
    assert_eq!(
        ret(&src),
        4 * 100000000 + 2 * 10000000 + 1000000 + 4 * 100000 + 4 * 10000 + 21 * 10 + 3
    );
}

#[test]
fn vec_index_and_removal_bounds_trap() {
    assert!(
        trap(&main_u32(
            "var v: Vec<u32> = Vec::new(); v.push(1); return v[1];"
        ))
        .contains("out of bounds")
    );
    assert!(
        trap(&main_u32(
            "var v: Vec<u32> = Vec::new(); return v.remove(0);"
        ))
        .contains("out of bounds")
    );
    assert!(
        trap(&main_u32(
            "var v: Vec<u32> = Vec::new(); v.push(1); v.swap(0, 1); return 0;"
        ))
        .contains("out of bounds")
    );
    // An empty Vec has no buffer: reading it by position finds nothing.
    assert_eq!(
        ret(
            "#[entry] fn main() -> u32 { let v: Vec<u8> = Vec::new(); var k = 0u32; for i in 0..v.len() { k += v[i] as u32; } match v.get(0) { Some(_) => { return 9; } None => { } } return k; }"
        ),
        0
    );
}

#[test]
fn allocation_failure_traps_and_try_variants_return_err() {
    // F3: the plain form traps when the size is past the limit, `try_*` gives `Err`.
    assert!(
        !trap(&main_u32(
            "var v: Vec<u64> = Vec::new(); v.reserve(0x7fffffffu32); return 0;"
        ))
        .is_empty()
    );
    assert_eq!(
        ret(&main_u32(
            "var v: Vec<u64> = Vec::new();
             var r = 0u32;
             match v.try_reserve(0x7fffffffu32) { Ok(_) => { r = 1; } Err(_) => { r = 2; } }
             match v.try_push(5u64) { Ok(_) => { r = r * 10 + 3; } Err(_) => { r = r * 10 + 4; } }
             let w: Result<Vec<u8>, AllocError> = Vec::try_with_capacity(4);
             match w { Ok(x) => { r = r * 10 + x.capacity(); } Err(_) => { } }
             let z: Result<Vec<u64>, AllocError> = Vec::try_with_capacity(0x40000000);
             match z { Ok(x) => { r = x.len(); } Err(_) => { r = r * 10 + 9; } }
             return r;"
        )),
        2349
    );
}

/// Review fix: `Map::try_reserve` is typed `Result<(), AllocError>`, and a count so large that
/// `len + n` would overflow `u32` gives `Err` (the plain form traps) instead of an overflow.
#[test]
fn map_try_reserve_reports_failure() {
    assert_eq!(
        ret(&main_u32(
            "var m: Map<u32, u32> = Map::new_unseeded();
             let _ = m.insert(1, 2);
             var r = 0u32;
             match m.try_reserve(0xffffffffu32) { Ok(_) => { r = 1; } Err(_) => { r = 2; } }
             match m.try_reserve(0x7fffffffu32) { Ok(_) => { r = r * 10 + 1; } Err(_) => { r = r * 10 + 2; } }
             match m.try_reserve(30) { Ok(_) => { r = r * 10 + 3; } Err(_) => { r = r * 10 + 4; } }
             let c = m.capacity();
             match m.get(&1) { Some(v) => { r = r * 10 + v; } None => { } }
             if c >= 31 { r = r * 10 + 5; }
             return r;"
        )),
        22325
    );
    let d = trap(&main_u32(
        "var m: Map<u32, u32> = Map::new(); let _ = m.insert(1, 2); m.reserve(0xffffffffu32); return 0;",
    ));
    assert!(!d.contains("overflow"), "{d}");
    let d = err(&main_u32(
        "var m: Map<u32, u32> = Map::new(); m.try_reserve(4); return 0;",
    ));
    assert_eq!(d.kind, "unused_result", "{}", d.to_json());
}

/// Runs `src` with at most `limit` heap slots live, as an allocator that runs out of memory.
fn run_limited(src: &str, limit: u64) -> Result<u64, onuri_interp::Diag> {
    let m = module(src);
    check(&m).map_err(|e| e[0].clone())?;
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.heap_limit = Some(limit);
    match vm.run_entry()? {
        Outcome::Returned(Val::Int { v, .. }) => Ok(v),
        o => panic!("{o:?}"),
    }
}

#[test]
fn out_of_memory_traps_or_is_reported_by_try() {
    // F3 on a real allocation failure (`heap.try_alloc_n`), not only the size limit: with 40
    // slots, a Vec<u32> grows 4 -> 8 -> 16 (live: the 16 and, while copying, the 8: 24) and the
    // step to 32 fails. `try_push` gives `Err` and leaves the vector as it was.
    let fill = |push: &str| {
        main_u32(&format!(
            "var v: Vec<u32> = Vec::new();
             var errs = 0u32;
             for i in 0u32..40 {{ {push} }}
             var sum = 0u32;
             for j in 0..v.len() {{ sum += v[j]; }}
             return errs * 100000 + v.len() * 1000 + sum;"
        ))
    };
    let tried = fill("match v.try_push(i) { Ok(_) => { } Err(_) => { errs += 1; } }");
    assert_eq!(
        run_limited(&tried, 40).unwrap(),
        24 * 100000 + 16 * 1000 + 120
    );
    assert_eq!(ret(&tried), 40 * 1000 + 780);
    let plain = fill("v.push(i);");
    let d = run_limited(&plain, 40).unwrap_err();
    assert_eq!(d.kind, "trap", "{}", d.to_json());
    assert!(d.msg.contains("allocation failed"), "{}", d.msg);
    // Map: the entry store or the index table may fail; either way `try_insert` gives `Err`,
    // drops nothing it was not given, and the map keeps every entry it had.
    let map = main_u32(
        "var m: Map<u32, u32> = Map::new_unseeded();
         var errs = 0u32;
         for i in 0u32..64 { match m.try_insert(i, i + 1) { Ok(_) => { } Err(_) => { errs += 1; } } }
         var ok = 0u32;
         for i in 0u32..64 { match m.get(&i) { Some(v) => { if v == i + 1 { ok += 1; } } None => { } } }
         if ok != m.len() { return 999999; }
         return errs * 1000 + m.len();",
    );
    let r = run_limited(&map, 100).unwrap();
    assert!(
        {
            let (errs, len) = (r / 1000, r % 1000);
            errs > 0 && len > 0 && errs + len == 64
        },
        "{r}"
    );
    assert_eq!(ret(&map), 64);
}

#[test]
fn try_alloc_destination_is_checked() {
    let ir = |dst: &str| {
        format!(
            "onuri.ir 0\nentry\nfn @main() -> u32 {{\n^entry:\n    %d = stack.alloc ptr<{dst}, private>\n    %n = const u32 4\n    %ok = heap.try_alloc_n u32, %n, %d\n    %r = zext.u32 %ok\n    ret %r\n}}\n"
        )
    };
    let good = onuri_interp::parse::parse(&ir("u32")).unwrap();
    check(&good).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    let mut vm = Machine::new(&good, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry(),
        Ok(Outcome::Returned(Val::Int { v: 1, .. }))
    ));
    let mut vm = Machine::new(&good, EmbeddedHost::new(0)).unwrap();
    vm.heap_limit = Some(3);
    assert!(matches!(
        vm.run_entry(),
        Ok(Outcome::Returned(Val::Int { v: 0, .. }))
    ));
    let bad = onuri_interp::parse::parse(&ir("u8")).unwrap();
    let e = check(&bad).unwrap_err();
    assert!(e[0].msg.contains("destination"), "{}", e[0].to_json());
    // Under `no_heap` it is a heap allocation like any other.
    let nh = onuri_interp::parse::parse(&ir("u32").replace("entry\nfn", "entry\ncap(no_heap)\nfn"))
        .unwrap();
    assert_eq!(check(&nh).unwrap_err()[0].kind, "capability");
    // The message names IR types, not Rust debug output.
    assert!(
        e[0].msg.contains("ptr<ptr<u8, private>, private>"),
        "{}",
        e[0].msg
    );
}

fn ir_main(body: &str) -> String {
    format!("onuri.ir 0\nentry\nfn @main() -> u32 {{\n^entry:\n{body}\n}}\n")
}

/// Review fixes in the IR: the count of `heap.alloc_n`/`heap.try_alloc_n` is unsigned (an `i8`
/// -1 was 255 in the interpreter and sign-extended natively), `field.addr` needs a pointer to a
/// struct with that field, the interpreter frees only what `heap.alloc*` returned, and a huge
/// `try_alloc_n` gives `false` instead of exhausting the host's memory.
#[test]
fn heap_ir_rules_are_verified() {
    for (n, op) in [
        ("i8 -1", "%p = heap.alloc_n u32, %n"),
        ("i32 4", "%ok = heap.try_alloc_n u32, %n, %d"),
    ] {
        let m = onuri_interp::parse::parse(&ir_main(&format!(
            "    %d = stack.alloc ptr<u32, private>\n    %n = const {n}\n    {op}\n    %r = const u32 0\n    ret %r"
        )))
        .unwrap();
        let e = check(&m).unwrap_err();
        assert!(e[0].msg.contains("unsigned integer"), "{}", e[0].to_json());
    }
    for (ty, want) in [
        ("unit", "pointer to a struct, got ptr<unit, private>"),
        ("u32", "pointer to a struct, got ptr<u32, private>"),
    ] {
        let m = onuri_interp::parse::parse(&ir_main(&format!(
            "    %s = stack.alloc {ty}\n    %f = field.addr %s, 0\n    %r = const u32 0\n    ret %r"
        )))
        .unwrap();
        let e = check(&m).unwrap_err();
        assert!(e[0].msg.contains(want), "{}", e[0].to_json());
    }
    // `heap.free` of a stack object is a runtime error, not a reset of the live count.
    let m = onuri_interp::parse::parse(&ir_main(
        "    %s = stack.alloc u32\n    heap.free %s\n    %r = const u32 0\n    ret %r",
    ))
    .unwrap();
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    let d = vm.run_entry().unwrap_err();
    assert!(d.msg.contains("heap.free needs"), "{}", d.to_json());
    // A request past the interpreter's object limit fails cleanly, even with no `heap_limit`.
    let m = onuri_interp::parse::parse(&ir_main(
        "    %d = stack.alloc ptr<u64, private>\n    %n = const u32 0x10000000\n    %ok = heap.try_alloc_n u64, %n, %d\n    %r = zext.u32 %ok\n    ret %r",
    ))
    .unwrap();
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert!(matches!(
        vm.run_entry(),
        Ok(Outcome::Returned(Val::Int { v: 0, .. }))
    ));
}

const CONN: &str = "global var log: [u32; 16] = [0u32; 16];
global var n: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { log[n] = c.id; n = n + 1; }
fn logged() -> u32 { var r = 0u32; var i = 0u32; while i < n { r = r * 10 + log[i]; i = i + 1; } return r; }
";

#[test]
fn resources_drop_exactly_once_in_index_order() {
    // Dropping the Vec drops the elements left, in index order; popped ones drop where they go.
    let src = format!(
        "{CONN}#[entry] fn main() -> u32 {{
            {{
                var v: Vec<Conn> = Vec::new();
                for i in 1u32..6 {{ v.push(Conn {{ id: i }}); }}
                let p = v.pop();          // 5, dropped at the end of this block
                let r = v.remove(1);      // 2, moved out
                consume(r);               // drops 2 now
                v.truncate(2);            // drops 4
            }}                            // latest first: p drops 5, then v drops 1 3
            return logged();
        }}
        fn consume(c: Conn) {{ }}"
    );
    assert_eq!(ret(&src), 24513);
    // Map values and fixed collections follow the same order (insertion order).
    let src = format!(
        "{CONN}#[entry] fn main() -> u32 {{
            {{
                var m: Map<u32, Conn> = Map::new();
                let _ = m.insert(7, Conn {{ id: 3 }});
                let _ = m.insert(1, Conn {{ id: 1 }});
                let old = m.insert(7, Conn {{ id: 2 }});   // replaces 3, which `old` holds
                var f: FixedVec<Conn, 2> = FixedVec::new();
                let _ = f.push(Conn {{ id: 4 }});
                let back = f.push(Conn {{ id: 5 }});
                let full = f.push(Conn {{ id: 6 }});      // Err(6): the element comes back
                match full {{ Ok(_) => {{ }} Err(c) => {{ consume(c); }} }}
                let _ = back;
                let _ = old;
            }}
            return logged();
        }}
        fn consume(c: Conn) {{ }}"
    );
    // 6 (consumed), then scope end, latest first: old(3), f (4 5), m (2 1).
    assert_eq!(ret(&src), 634521);
}

/// Review fix (resource duplication): reading a movable element by index would make a second
/// owner of it (a closed `Conn` still used, a `Vec` header freed twice).
#[test]
fn a_movable_element_cannot_be_copied_out_by_index() {
    for body in [
        "var v: Vec<Conn> = Vec::new(); v.push(Conn { id: 7 }); var c = v[0]; v.clear(); return n * 100 + c.id;",
        "var v: Vec<Conn> = Vec::new(); v.push(Conn { id: 7 }); let c = v[0]; return c.id;",
        "var v: Vec<Conn> = Vec::new(); v.push(Conn { id: 7 }); return first(v.as_slice());",
        "var f: FixedVec<Conn, 2> = FixedVec::new(); let _ = f.push(Conn { id: 7 }); return first(f.as_slice());",
        "var v: Vec<Conn> = Vec::new(); v.push(Conn { id: 7 }); consume(v[0]); return 0;",
        "var w: Vec<Vec<u32>> = Vec::new(); w.push(Vec::new()); let inner = w[0]; return 0;",
        "var f: FixedVec<Conn, 2> = FixedVec::new(); let _ = f.push(Conn { id: 7 }); let c = f[0]; return c.id;",
    ] {
        let src = format!(
            "{CONN}fn first(s: &[Conn]) -> u32 {{ let c = s[0]; return c.id; }}
fn consume(c: Conn) {{ }}
#[entry] fn main() -> u32 {{ {body} }}"
        );
        let d = err(&src);
        assert!(
            d.msg.contains("out of an index")
                || d.msg.contains("by its name or field")
                || d.msg.contains("stage 1"),
            "{body}: {}",
            d.to_json()
        );
    }
    // Copying plain-data elements, reading fields in place, and moving elements out still work.
    let src = format!(
        "{CONN}fn id(c: &Conn) -> u32 {{ return c.id; }}
struct P {{ x: u32 }}
#[entry] fn main() -> u32 {{ var v: Vec<Conn> = Vec::new(); v.push(Conn {{ id: 7 }}); v.push(Conn {{ id: 8 }});
    var ps: Vec<P> = Vec::new(); ps.push(P {{ x: 3 }}); var p = ps[0];
    let k = v[0].id;
    v.swap(0, 1);
    let c = v.remove(0); let s = id(&c);
    return k * 100 + s * 10 + p.x; }}"
    );
    assert_eq!(ret(&src), 783);
}

#[test]
fn map_basics_and_insertion_order() {
    let body = |new: &str| {
        main_u32(&format!(
            "var m: Map<u32, u32> = {new};
             for i in 0u32..100 {{ let _ = m.insert((i * 37) % 101, i); }}
             let a = m.insert(37, 1000);
             var r = 0u32;
             match a {{ Some(x) => {{ r = x; }} None => {{ r = 999; }} }}
             match m.get(&37u32) {{ Some(x) => {{ r = r * 10000 + x; }} None => {{ }} }}
             match m.remove(&0u32) {{ Some(x) => {{ r = r + x; }} None => {{ }} }}
             match m.remove(&0u32) {{ Some(_) => {{ r = 0; }} None => {{ }} }}
             if m.contains_key(&74u32) && !m.contains_key(&0u32) {{ r += 7; }}
             var order = 0u32; var k = 0u32;
             for i in 0..m.len() {{
                 match m.entry_at(i) {{ Some(e) => {{ if k < 3 {{ order = order * 1000 + e.key; }} k += 1; }} None => {{ }} }}
             }}
             match m.entry_at(m.len()) {{ Some(_) => {{ r = 0; }} None => {{ }} }}
             return r * 0 + order * 0 + r + m.len() * 0 + order + k * 0;"
        ))
    };
    // Insertion order (the last entry moves into the removed key's hole), independent of the seed.
    let seeded = ret(&body("Map::new()"));
    assert_eq!(seeded, ret(&body("Map::new_unseeded()")));
    assert_eq!(seeded, ret(&body("Map::with_capacity(4)")));
    // a = Some(1) (key 37 was inserted at i = 1), get = 1000, remove(0) = 0; order: 27 (the
    // last insertion, i = 99, moved into the removed key's slot), 37, 74.
    assert_eq!(seeded, (10000 + 1000 + 7) + 27037074);
}

#[test]
fn map_struct_keys_and_seed() {
    let src = "struct P { x: i32, y: bool }
#[entry] fn main() -> u32 {
    var m: Map<P, u64> = Map::new();
    let _ = m.insert(P { x: -1, y: true }, 5u64);
    let _ = m.insert(P { x: -1, y: false }, 6u64);
    let k = P { x: -1, y: false };
    match m.get(&k) { Some(v) => { return v as u32; } None => { return 0; } }
}";
    assert_eq!(ret(src), 6);
    let m = module(src);
    // Seeded by default: the seed comes from the host (`@rand_seed`); the interpreter's is fixed.
    assert!(m.ext("@rand_seed").is_some());
    let unseeded = module(&src.replace("Map::new()", "Map::new_unseeded()"));
    assert!(unseeded.ext("@rand_seed").is_none());
}

/// ADR-0030: the `Map` generator reuses a source declaration of `rand_seed`, so it must be
/// `() -> u64`. Any other signature is rejected (a `-> u32` one stored a `u32` into the `u64`
/// seed); the right one, in a program or a C library, is accepted and is the seed.
#[test]
fn a_source_rand_seed_must_have_the_runtime_signature() {
    let map = "var m: Map<u32, u32> = Map::new(); let _ = m.insert(1u32, 2u32);";
    for decl in [
        "extern fn rand_seed() -> u32;",
        "extern fn rand_seed() -> i64;",
        "extern fn rand_seed(x: u32) -> u64;",
        "extern fn rand_seed();",
    ] {
        let src = format!("{decl}\n#[entry] fn main() -> u32 {{ {map} return 0; }}");
        let d = err(&src);
        assert!(
            d.extra
                .iter()
                .any(|(k, v)| *k == "rule" && v == "runtime_import_signature"),
            "{decl}: {}",
            d.to_json()
        );
        let lib =
            format!("// lib\n{decl}\n#[export(\"f\")] pub fn f() -> u32 {{ {map} return 0; }}");
        let d = onuri_interp::front::compile_library(&lib, Candidate::A).unwrap_err();
        assert!(d.msg.contains("`rand_seed`"), "{decl}: {}", d.to_json());
    }
    let ok = format!(
        "extern fn rand_seed() -> u64;\n#[entry] fn main() -> u32 {{ {map} return (rand_seed() as u32) - (rand_seed() as u32); }}"
    );
    assert_eq!(ret(&ok), 0);
}

#[test]
fn fixed_string_is_bounded_text() {
    // RFC-0007 4.5 `FixedString<N>` over RFC-0006 text: `push_str` takes `&str` only, gives
    // `Err` (writing nothing) when full, and `as_str()` is a shared `&str` view.
    assert_eq!(
        ret(&main_u32(
            r#"var s: FixedString<8> = FixedString::new();
             var r = 0u32;
             match s.push_str("한글") { Ok(_) => { } Err(_) => { r += 1000; } }
             match s.push_str("abc") { Ok(_) => { r += 2000; } Err(_) => { } }
             let _ = s.push_str("ab");
             if s.as_str() == "한글ab" { r += 100; }
             r += s.byte_len() * 10 + s.as_str().count_scalars();
             r += s.capacity() * 10000;
             return r;"#
        )),
        80000 + 100 + 84
    );
    let global = r#"#![cap(no_heap)]
global var g: FixedString<16> = FixedString::new();
fn n(t: &str) -> u32 { return t.byte_len(); }
#[entry] fn main() -> u32 {
    var r = 0u32;
    critical {
        let _ = g.push_str("a😀");
        for c in g.as_str().chars() { r += c; }
        r += n(g.as_str()) * 1000000;
        g.clear();
        r += g.byte_len();
    }
    return r;
}"#;
    assert_eq!(ret(global), 5 * 1000000 + 97 + 0x1F600);
    let no_heap = module(global);
    assert!(
        no_heap
            .fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .all(|i| !matches!(
                i.op,
                Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapTryAllocN(..)
            ))
    );
    for (body, want) in [
        ("return s.len();", "byte_len"),
        ("return s[0] as u32;", "cannot be indexed"),
        (
            "let b = [0u8; 2]; let _ = s.push_str(&b); return 0;",
            "takes text",
        ),
        ("let x = s.as_slice(); return 0;", "use `as_str()`"),
        ("for c in &s { } return 0;", "is text"),
        (
            "let v = s.as_str(); let _ = s.push_str(\"x\"); return v.byte_len();",
            "borrows",
        ),
    ] {
        let d = err(&main_u32(&format!(
            "var s: FixedString<8> = FixedString::new(); {body}"
        )));
        assert!(d.msg.contains(want), "{body}: {}", d.to_json());
    }
    let d = err(&main_u32(
        "var s: FixedString<8> = FixedString::new(); s.push_str(\"x\"); return 0;",
    ));
    assert_eq!(d.kind, "unused_result");
}

#[test]
fn fixed_types_need_no_heap() {
    let src = "#![cap(no_heap)]
global var q: FixedVec<u32, 4> = FixedVec::new();
global var t: FixedMap<u16, u32, 3> = FixedMap::new();
#[entry] fn main() -> u32 {
    var r = 0u32;
    critical {
        for i in 0u32..6 { match q.push(i + 1) { Ok(_) => { } Err(x) => { r += x; } } }
        let _ = q.pop();
        q[0] = 7;
        for x in &q { r = r * 10 + x; }
    }
    var local: FixedMap<u16, u32, 3> = FixedMap::new();
    for k in 0u16..4 {
        match local.insert(k, k as u32 * 2) {
            Ok(_) => { }
            Err(e) => { r = r * 100 + e.key as u32 + e.value; }
        }
    }
    let _ = local.remove(&1u16);
    for e in &local { r = r * 10 + e.value; }
    critical { let _ = t.insert(1, 1); r += t.len(); }
    return r;
}";
    let m = module(src);
    let report = check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    // E1: no heap type, no heap operation, no allocator.
    assert!(
        !m.fns
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(
                i.op,
                Op::HeapAlloc(_) | Op::HeapAllocN(..) | Op::HeapFree(_)
            ))
    );
    let (v, heap) = run(src).unwrap();
    assert_eq!(heap, 0);
    // pushes: Err(5) + Err(6) = 11; then 7 2 3 -> 11723; FixedMap: Err(3, 6) -> *100 + 9;
    // after remove(1): 0 4 -> *10 + 0, *10 + 4; then t.len() = 1.
    assert_eq!(v, ((11723 * 100 + 9) * 10) * 10 + 4 + 1);
    // E3: a fixed collection counts in the stack bound with its full capacity.
    let bound = |src: &str| {
        let m = module(src);
        check(&m)
            .unwrap()
            .stack_bounds
            .iter()
            .find(|(f, _)| f == "@main")
            .unwrap()
            .1
    };
    let small = bound(
        "#[cap(no_heap)] #[entry] fn main() -> u32 { var v: FixedVec<u64, 1> = FixedVec::new(); let _ = v.push(1u64); return v.len(); }",
    );
    let big = bound(
        "#[cap(no_heap)] #[entry] fn main() -> u32 { var v: FixedVec<u64, 65> = FixedVec::new(); let _ = v.push(1u64); return v.len(); }",
    );
    assert!(big >= small + 64 * 8, "{small} {big}");
    let _ = report;
}

#[test]
fn ring_is_shared_with_a_handler_without_critical() {
    let src = "#![cap(no_heap)]
global var rx: Ring<u32, 4> = Ring::new();
global var got: Atomic<u32> = 0;
#[handler(interrupt(1))] fn tick() { let _ = rx.push(7); }
#[entry] fn main() -> u32 {
    var r = 0u32;
    for i in 0u32..6 { match rx.push(i) { Ok(_) => { } Err(x) => { r += x * 100; } } }
    r += rx.len() * 10;
    loop { match rx.pop() { Some(x) => { r += x; } None => { break; } } }
    got.store(r);
    return r;
}";
    let m = module(src);
    check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
    // 4 fit: Err(4) + Err(5) = 900, len 4, popped 0+1+2+3.
    assert_eq!(ret(src), 900 + 40 + 6);
    assert!(
        err("global var r: Ring<u32, 3> = Ring::new();\n#[entry] fn main() -> u32 { return 0; }")
            .msg
            .contains("power-of-two")
    );
}

#[test]
fn r2_heap_types_cannot_be_named_under_no_heap_or_gpu() {
    let cases = [
        ("Vec<u32>", "fn f(v: &Vec<u32>) -> u32 { return v.len(); }"),
        ("Vec<u32>", "fn f(v: Vec<u32>) -> u32 { return 0; }"),
        (
            "Vec<u32>",
            "fn f() -> u32 { let v: Vec<u32> = Vec::new(); return v.len(); }",
        ),
        ("Vec<u32>", "fn f() -> Vec<u32> { return Vec::new(); }"),
        (
            "Map<u32, u32>",
            "fn f(m: &Map<u32, u32>) -> u32 { return m.len(); }",
        ),
        (
            "Map<u32, u32>",
            "fn f() -> u32 { var m: Map<u32, u32> = Map::new_unseeded(); let _ = m.insert(1, 2); return 0; }",
        ),
        (
            "FixedVec<Vec<u8>, 4>",
            "fn f() -> u32 { let v: FixedVec<Vec<u8>, 4> = FixedVec::new(); return v.len(); }",
        ),
        ("H", "fn f(h: &H) -> u32 { return h.n; }"),
    ];
    for cap in ["no_heap", "gpu"] {
        for (ty, f) in cases {
            let src = format!(
                "struct H {{ v: Vec<u8>, n: u32 }}\n#[cap({cap})] {f}\n#[entry] fn main() -> u32 {{ return 0; }}"
            );
            let d = err(&src);
            assert_eq!(d.kind, "capability", "{cap} {f}: {}", d.to_json());
            let get = |k: &str| {
                d.extra
                    .iter()
                    .find(|(x, _)| *x == k)
                    .map(|(_, v)| v.clone())
                    .unwrap()
            };
            assert_eq!(get("type"), ty, "{f}");
            assert_eq!(get("cap"), cap);
            let fix = get("fix");
            assert!(fix.contains("&[") || fix.contains("Fixed"), "{fix}");
        }
    }
    // A `#![cap(no_heap)]` module names no heap type even in a type it declares and never uses.
    for (decl, ty) in [
        ("struct H { v: Vec<u8> }", "Vec"),
        ("enum E { A, B(Map<u32, u32>) }", "Map"),
        ("struct F { v: FixedVec<Vec<u8>, 2> }", "Vec"),
        ("struct B { b: Box<u32> }", "Box"),
    ] {
        let d = err(&format!(
            "#![cap(no_heap)]\n{decl}\n#[entry] fn main() -> u32 {{ return 0; }}"
        ));
        assert_eq!(d.kind, "capability", "{decl}: {}", d.to_json());
        assert!(
            d.extra.iter().any(|(k, v)| *k == "type" && v == ty),
            "{}",
            d.to_json()
        );
    }
    // The boundary type: a slice of a fixed collection or an array is accepted (stage 1 lends no
    // `Vec` as a slice, RFC-0007 section 11).
    let ok = "#[cap(no_heap)] fn count(xs: &[u32]) -> u32 { var n = 0u32; for x in xs { if x > 1 { n += 1; } } return n; }
#[entry] fn main() -> u32 { var v: Vec<u32> = Vec::new(); v.push(1); v.push(2); v.push(3);
    var f: FixedVec<u32, 8> = FixedVec::new(); for i in 0..v.len() { let _ = f.push(v[i]); }
    return count(f.as_slice()); }";
    assert_eq!(ret(ok), 2);
}

#[test]
fn borrow_rule_a_no_push_while_iterating_or_borrowed() {
    // Rule A on the fixed collections, the ones that can still be viewed in stage 1.
    let d = err(&main_u32(
        "var v: FixedVec<u32, 4> = FixedVec::new(); let _ = v.push(1); for x in &v { let _ = v.push(x); } return 0;",
    ));
    assert!(
        d.msg.contains("borrowed") && d.msg.contains("`v`"),
        "{}",
        d.msg
    );
    let d = err(&main_u32(
        "var m: FixedMap<u32, u32, 4> = FixedMap::new(); for e in &m { let _ = m.insert(e.key, 1); } return 0;",
    ));
    assert!(d.msg.contains("borrowed"), "{}", d.msg);
    let d = err(&main_u32(
        "var v: FixedVec<u32, 4> = FixedVec::new(); let _ = v.push(1); let s = v.as_slice(); let _ = v.push(2); return s[0];",
    ));
    assert!(d.msg.contains("changed while"), "{}", d.msg);
    let d = err(&main_u32(
        "var v: FixedVec<u32, 4> = FixedVec::new(); for x in &mut v { let n = v.len(); *x = n; } return 0;",
    ));
    assert!(d.msg.contains("borrowed with `&mut`"), "{}", d.msg);
    // A map's entries are not lent mutably (the keys index the table).
    let d = err(&main_u32(
        "var m: FixedMap<u32, u32, 4> = FixedMap::new(); for e in &mut m { } return 0;",
    ));
    assert!(d.msg.contains("mutably"), "{}", d.msg);
    // Mutating through an immutable binding.
    let d = err(&main_u32(
        "let v: Vec<u32> = Vec::new(); v.push(1); return 0;",
    ));
    assert!(d.msg.contains("not mutable"), "{}", d.msg);
}

#[test]
fn ignored_results_are_errors() {
    for stmt in ["v.try_push(1);", "v.try_reserve(4);", "f.push(1);"] {
        let d = err(&main_u32(&format!(
            "var v: Vec<u32> = Vec::new(); var f: FixedVec<u32, 2> = FixedVec::new(); {stmt} return 0;"
        )));
        assert_eq!(d.kind, "unused_result", "{stmt}: {}", d.to_json());
    }
    let d = err(&main_u32(
        "var v: Vec<u32> = Vec::new(); let r = v.try_push(1); return 0;",
    ));
    assert_eq!(d.kind, "unused_result");
    // `let _ =` and `?` are uses.
    assert_eq!(
        ret("fn add(v: &mut Vec<u32>) -> Result<u32, AllocError> { v.try_push(4)?; return Ok(v.len()); }
#[entry] fn main() -> u32 { var v: Vec<u32> = Vec::new(); let _ = v.try_push(1); match add(&mut v) { Ok(n) => { return n; } Err(_) => { return 0; } } }"),
        2
    );
}

/// Review fixes: zero-sized elements, fixed capacities past 2^31 and `Map<K, ()>` (sets, a
/// scope cut) are rejected with a message; a trap inside a generated method reports the line of
/// the call in the source and names the method.
#[test]
fn element_and_capacity_limits_and_trap_lines() {
    for (src, want) in [
        (
            "struct E { }\n#[entry] fn main() -> u32 { var v: Vec<E> = Vec::new(); v.push(E { }); return v.len(); }",
            "zero-sized",
        ),
        (
            "struct E { }\n#[entry] fn main() -> u32 { var v: FixedVec<E, 4> = FixedVec::new(); return v.len(); }",
            "zero-sized",
        ),
        (
            "#[entry] fn main() -> u32 { var v: FixedVec<u8, 4294967296> = FixedVec::new(); return v.len(); }",
            "at most 2^31",
        ),
        (
            "#[entry] fn main() -> u32 { var m: FixedMap<u32, u32, 2147483649> = FixedMap::new(); return m.len(); }",
            "at most 2^31",
        ),
        (
            "#[entry] fn main() -> u32 { var m: Map<u32, ()> = Map::new(); return m.len(); }",
            "`()`",
        ),
    ] {
        let d = err(src);
        assert!(d.msg.contains(want), "{src}: {}", d.to_json());
    }
    let d = run(&main_u32(
        "var v: Vec<u32> = Vec::new();\n v.push(1);\n return v.remove(5);",
    ))
    .unwrap_err();
    assert_eq!((d.kind, d.line), ("trap", 3), "{}", d.to_json());
    assert!(
        d.extra
            .iter()
            .any(|(k, v)| *k == "in" && v == "@Vec<u32>.remove"),
        "{}",
        d.to_json()
    );
}

#[test]
fn key_bound_and_other_rejections() {
    for (src, want) in [
        ("let m: Map<f32, u32> = Map::new();", "not `Key`"),
        (
            "let m: FixedMap<f64, u32, 4> = FixedMap::new();",
            "not `Key`",
        ),
        ("let m: Map<Q, u32> = Map::new();", "not `Key`"),
        ("let v = Vec::new();", "write the type"),
        ("let v: Vec<u32> = Map::new();", "expected Vec<u32>"),
        (
            "let v: Vec<u32> = Vec::new_in(Arena);",
            "allocator set is closed",
        ),
        ("let v: Vec<[u8; 4]> = Vec::new();", "arrays"),
        ("let v: FixedVec<u8, 0> = FixedVec::new();", "at least 1"),
        (
            "let s: FixedString<u8, 8> = FixedString::new();",
            "FixedString<N>",
        ),
        (
            "var v: Vec<u32> = Vec::new(); v.frob();",
            "no method `frob`",
        ),
        (
            "var v: Map<u32, u32> = Map::new(); let _ = v.get(1u32);",
            "by reference",
        ),
    ] {
        let d = err(&format!(
            "struct Q {{ f: f32 }}\n{}",
            main_u32(&format!("{src} return 0;"))
        ));
        assert!(d.msg.contains(want), "{src}: {}", d.to_json());
    }
    // RFC-0012 §4.7.1: a global `Vec` is static zero data; only `Vec::new()` initializes it.
    assert!(
        err("global var v: Vec<u32> = Vec::with_capacity(2);\n#[entry] fn main() -> u32 { return 0; }")
            .msg
            .contains("starts empty: `= Vec::new()`")
    );
    assert!(
        err("struct Vec { a: u32 }\n#[entry] fn main() -> u32 { return 0; }")
            .msg
            .contains("std name")
    );
    assert!(err("#[entry] fn main() -> u32 { for x in 0u32..3 { } let r: Ring<u32, 4> = Ring::new(); for x in &r { } return 0; }").msg.contains("not iterable"));
}

#[test]
fn growth_is_visible_heap_work() {
    // Doubling from 4: 4 8 16 32 64 128 -> 6 allocations and 5 frees, then the drop frees the last.
    let (v, heap) = run(&main_u32(
        "var v: Vec<u32> = Vec::new(); for i in 0u32..100 { v.push(i); } return v[99];",
    ))
    .unwrap();
    assert_eq!(v, 99);
    assert_eq!(heap, 12);
    // `with_capacity` up front: one allocation and one free.
    let (_, heap) = run(&main_u32("var v: Vec<u32> = Vec::with_capacity(100); for i in 0u32..100 { v.push(i); } return v[99];")).unwrap();
    assert_eq!(heap, 2);
}

const GROW: &str = "fn g(v: &mut Vec<u32>) -> u32 { for i in 0u32..100 { v.push(i); } return 7; }
resource struct S { v: Vec<u32> }
fn gs(s: &mut S) -> u32 { return g(&mut s.v); }
fn rs(a: &[u32], b: u32) -> u32 { return a.len() + b; }
";

/// Review fix (use after free): the right side of `=` and `op=` runs before the place's address
/// is computed (Rust's order), so a call that grows the `Vec` cannot leave it dangling.
#[test]
fn assignment_evaluates_the_right_side_before_the_place() {
    let cases = [
        (
            "v[0] = g(&mut v); return v[0] * 1000 + v.len();",
            7 * 1000 + 102,
        ),
        (
            "v[0] += g(&mut v); return v[0] * 1000 + v.len();",
            8 * 1000 + 102,
        ),
        (
            "v[1] = v.len(); v[1] *= g(&mut v); return v[1] * 1000 + v.len();",
            14 * 1000 + 102,
        ),
    ];
    for (body, want) in cases {
        let src = format!(
            "{GROW}#[entry] fn main() -> u32 {{ var v: Vec<u32> = Vec::new(); v.push(1); v.push(1); {body} }}"
        );
        assert_eq!(ret(&src), want, "{body}");
    }
    let src = format!(
        "{GROW}#[entry] fn main() -> u32 {{ var s = S {{ v: Vec::new() }}; s.v.push(1); s.v.push(1);
            s.v[0] = g(&mut s.v); let a = s.v[0];
            s.v[1] = gs(&mut s); s.v[1] += gs(&mut s);
            return a * 100000 + s.v[1] * 1000 + s.v.len(); }}"
    );
    assert_eq!(ret(&src), 7 * 100000 + 14 * 1000 + 302);
    // Fixed arrays and plain places keep their meaning.
    assert_eq!(
        ret(&main_u32(
            "var a = [1u32; 3]; a[1] = 2; a[2] = 3; var i = 0u32; a[i] = 5; a[1] += a[0]; a[2] -= 1; return a[0] * 100 + a[1] * 10 + a[2];"
        )),
        572
    );
}

/// Review fix: a later argument (or a method argument, or an index) may not change a collection
/// that an earlier argument or the receiver already points into, wherever the `&mut` sits.
#[test]
fn a_nested_mut_borrow_conflicts_with_a_live_view() {
    for (body, what) in [
        // Stage 1 (RFC-0007 section 11): a `Vec` is never lent as a view at all.
        ("return rs(v.as_slice(), g(&mut v));", "stage 1"),
        ("return rs(v.as_slice(), 1 + g(&mut v));", "stage 1"),
        ("return rs(&v[0..1], 1 + g(&mut v));", "stage 1"),
        ("v.push(g(&mut v)); return 0;", "receiver"),
        (
            "var w: Vec<u32> = Vec::new(); w.push(0); return w[g(&mut w)];",
            "the index changes",
        ),
    ] {
        let src = format!(
            "{GROW}fn h(w: &mut Vec<Vec<u32>>) -> u32 {{ w.push(Vec::new()); return 0; }}
#[entry] fn main() -> u32 {{ var v: Vec<u32> = Vec::new(); v.push(1); {body} }}"
        );
        let d = err(&src);
        assert!(d.msg.contains(what), "{body}: {}", d.to_json());
    }
    // The same rule for the views that stage 1 keeps (a fixed collection's inline storage).
    let d = err(&format!(
        "{GROW}fn gf(f: &mut FixedVec<u32, 4>) -> u32 {{ f.clear(); return 0; }}
#[entry] fn main() -> u32 {{ var f: FixedVec<u32, 4> = FixedVec::new(); let _ = f.push(1); return rs(f.as_slice(), gf(&mut f)); }}"
    ));
    assert!(d.msg.contains("changed by a later one"), "{}", d.to_json());
    // A copy taken before the growth is fine.
    let src = format!(
        "{GROW}#[entry] fn main() -> u32 {{ var v: Vec<u32> = Vec::new(); v.push(5); return v[0] + g(&mut v) + v.len(); }}"
    );
    assert_eq!(ret(&src), 5 + 7 + 101);
}

// The views stage 1 keeps are of fixed collections of plain data (RFC-0007 section 11); the
// borrow check on them is what these tests exercise.
const SCAN: &str = "fn g(v: &mut FixedVec<u32, 1024>) -> u32 { for i in 0u32..1000 { let _ = v.push(i); } return 0; }
fn consume(v: FixedVec<u32, 1024>) { }
fn id(x: &[u32]) -> &[u32] { return x; }
fn idm(x: &mut [u32]) -> &mut [u32] { return x; }
resource struct Scan { data: &[u32], at: u32 }
resource struct MScan { data: &mut [u32], at: u32 }
resource struct Pair { a: &[u32], b: &[u32] }
";

/// Review fix (use after free, native silently wrong): a view stored in a struct literal field
/// borrows its source exactly like `let r = <view>;`, whatever form produces the view, and the
/// fields of one literal are checked against each other like the arguments of one call. (v0 keeps
/// view holders out of other resources and enum payloads, so there is nothing nested to test.)
#[test]
fn a_view_stored_in_a_literal_borrows_its_source() {
    for (body, what) in [
        (
            "let r = v.as_slice(); consume(v); return r[0];",
            "`v` is changed while `r` borrows it",
        ),
        // The four reported forms.
        (
            "let s = Scan { data: v.as_slice(), at: 0 }; let k = g(&mut v); return s.data[0] + k;",
            "`v` is changed while `s` borrows it",
        ),
        (
            "let s = Scan { data: v.as_slice(), at: g(&mut v) }; return s.data[0];",
            "used in a conflicting way by another",
        ),
        (
            "let s = Scan { data: v.as_slice(), at: 0 }; consume(v); return s.data[0];",
            "`v` is changed while `s` borrows it",
        ),
        (
            "let s = Scan { data: v.as_slice(), at: 0 }; v.clear(); let _ = v.push(7); return s.data[0];",
            "`v` is changed while `s` borrows it",
        ),
        // The other view-producing forms.
        (
            "let s = Scan { data: &v[0..1], at: 0 }; v.clear(); return s.data[0];",
            "`v` is changed while `s` borrows it",
        ),
        (
            "let s = Scan { data: id(id(v.as_slice())), at: 0 }; v.clear(); return s.data[0];",
            "`v` is changed while `s` borrows it",
        ),
        (
            "let s = Scan { data: unsafe { v.as_slice() }, at: 0 }; v.clear(); return s.data[0];",
            "`v` is changed while `s` borrows it",
        ),
        (
            "let r = v.as_slice(); let s = Scan { data: r, at: 0 }; v.clear(); return s.data[0];",
            "`v` is changed while `s` borrows it",
        ),
        (
            "let s = Scan { data: v.as_slice(), at: 0 }; let t = Scan { data: s.data, at: 1 }; v.clear(); return t.data[0];",
            "`v` is changed while `t` borrows it",
        ),
        (
            "let s = Scan { data: v.as_slice(), at: 0 }; let d = s.data; v.clear(); return d[0];",
            "`v` is changed while `d` borrows it",
        ),
        (
            "let m = MScan { data: idm(v.as_mut_slice()), at: 0 }; let n = v.len(); return m.data[0] + n;",
            "`v` is used while `m` (a `&mut` borrow of it) is still in use",
        ),
        (
            "let p = Pair { a: v.as_slice(), b: idm(v.as_mut_slice()) }; return p.a[0];",
            "used in a conflicting way by another",
        ),
    ] {
        let src = format!(
            "{SCAN}#[entry] fn main() -> u32 {{ var v: FixedVec<u32, 1024> = FixedVec::new(); let _ = v.push(42); {body} }}"
        );
        let d = err(&src);
        assert!(d.msg.contains(what), "{body}: {}", d.to_json());
    }
    // Ending the holder's use first, or growing first and viewing after, is fine.
    for (body, want) in [
        (
            "let s = Scan { data: v.as_slice(), at: 0 }; let x = s.data[0]; let k = g(&mut v); return x + k + v.len();",
            42 + 1001,
        ),
        (
            "let k = g(&mut v); let s = Scan { data: v.as_slice(), at: k }; return s.data[1] + s.at;",
            0,
        ),
        (
            "let p = Pair { a: v.as_slice(), b: id(v.as_slice()) }; return p.a[0] + p.b[0];",
            84,
        ),
    ] {
        let src = format!(
            "{SCAN}#[entry] fn main() -> u32 {{ var v: FixedVec<u32, 1024> = FixedVec::new(); let _ = v.push(42); {body} }}"
        );
        assert_eq!(ret(&src), want, "{body}");
    }
}

const SAME: &str = "fn eat(t: FixedString<8>) { }
fn g(v: &mut FixedVec<u32, 1024>) { for i in 0u32..1000 { let _ = v.push(i); } }
resource struct Scan { data: &[u32], at: u32 }
";

/// Review fix (use after free, native silently wrong): the borrow check runs before a block is
/// lowered, so it knows the type of every name bound earlier in the same block (a reference to an
/// element, a holder moved or lent, a `Result` holding a view) and of inline text; where a type
/// cannot be told it borrows everything the initializer mentions, never nothing.
#[test]
fn names_of_the_same_block_are_typed_for_the_borrow_check() {
    let vv = "var vv: Vec<FixedString<8>> = Vec::new(); var t: FixedString<8> = FixedString::new(); let _ = t.push_str(\"ab\"); vv.push(t); let e = &vv[0];";
    let grow_vv = "for i in 0u32..1000 { vv.push(FixedString::new()); }";
    let v = "var v: FixedVec<u32, 1024> = FixedVec::new(); let _ = v.push(42);";
    let t = "var t: FixedString<8> = FixedString::new(); let _ = t.push_str(\"ab\");";
    for (body, what) in [
        // c08, c12: a view of an element's text, through a reference bound just before. Stage 1
        // has no reference into a `Vec` buffer, so `&vv[0]` itself is rejected.
        // (The borrow check, which runs first, may report the growth instead.)
        (
            format!("{vv} let b = e.as_str().as_bytes(); {grow_vv} return b[0] as u32;"),
            "stage 1|`vv` is changed while `b` borrows it",
        ),
        (
            format!(
                "{vv} let b = e.as_str().get(0..1); {grow_vv} match b {{ Some(s) => {{ return s.as_bytes()[0] as u32; }} None => {{ return 0; }} }}"
            ),
            "stage 1|`vv` is changed while `b` borrows it",
        ),
        // c15, c16: a view field read from a moved holder, and through a reference to one.
        (
            format!(
                "{v} let s = Scan {{ data: v.as_slice(), at: 0 }}; let s2 = s; let d = s2.data; g(&mut v); return d[0];"
            ),
            "`v` is changed while `d` borrows it",
        ),
        (
            format!(
                "{v} let s = Scan {{ data: v.as_slice(), at: 0 }}; let p = &s; let d = p.data; g(&mut v); return d[0];"
            ),
            "`v` is changed while `d` borrows it",
        ),
        // c01, c03, c07: inline text changed or moved while a view of it is in use.
        (
            format!(
                "{t} let b = t.as_str().as_bytes(); t.clear(); let _ = t.push_str(\"zz\"); return b[0] as u32;"
            ),
            "`t` is changed while `b` borrows it",
        ),
        (
            format!(
                "{t} let b = t.as_str().get(0..1); t.clear(); let _ = t.push_str(\"zz\"); match b {{ Some(s) => {{ return s.as_bytes()[0] as u32; }} None => {{ return 0; }} }}"
            ),
            "`t` is changed while `b` borrows it",
        ),
        (
            format!("{t} let b = t.as_str().as_bytes(); eat(t); return b[0] as u32;"),
            "`t` is changed while `b` borrows it",
        ),
    ] {
        let src = format!("{SAME}#[entry] fn main() -> u32 {{ {body} }}");
        let d = err(&src);
        assert!(
            what.split('|').any(|w| d.msg.contains(w)),
            "{body}: {}",
            d.to_json()
        );
    }
    // c13: `?` on a view holder bound in the same block.
    let d = err(&format!(
        "{SAME}fn f() -> Result<u32, Utf8Error> {{ var v: FixedVec<u8, 1024> = FixedVec::new(); let _ = v.push(97u8); let r = text::from_utf8(v.as_slice()); let s = r?; for i in 0u32..1000 {{ let _ = v.push(98u8); }} return Ok(s.as_bytes()[0] as u32); }}
#[entry] fn main() -> u32 {{ match f() {{ Ok(x) => {{ return x; }} Err(_) => {{ return 9; }} }} }}"
    ));
    assert!(
        d.msg.contains("`v` is changed while `s` borrows it"),
        "{}",
        d.to_json()
    );
    // d05: a later `let` of the same name is a new binding, not a use of the first ...
    assert_eq!(
        ret(&format!(
            "{SAME}#[entry] fn main() -> u32 {{ {v} let r = v.as_slice(); let x = r[0]; g(&mut v); let r = v.as_slice(); return x * 10000 + r.len(); }}"
        )),
        42 * 10000 + 1001
    );
    // ... but its initializer still uses the first.
    let d = err(&format!(
        "{SAME}#[entry] fn main() -> u32 {{ {v} let r = v.as_slice(); g(&mut v); let r = r[0]; return r; }}"
    ));
    assert!(
        d.msg.contains("`v` is changed while `r` borrows it"),
        "{}",
        d.to_json()
    );
}

/// Every view-producing form, bound every way (in the same block, a nested block or a branch,
/// through an alias, a holder, a reference to a holder or a moved holder), against every action
/// that invalidates it (grow, clear, move, `&mut` call), placed in the same block, a nested block,
/// a branch or a loop: each must be rejected, and the same program without the action must run
/// (or be one the language rejects anyway).
#[test]
fn every_view_binding_is_checked_against_every_invalidation() {
    const PRE: &str = "fn id(x: &[u32]) -> &[u32] { return x; }
fn eatv(v: FixedVec<u32, 1024>) { }
fn growv(v: &mut FixedVec<u32, 1024>) { for i in 0u32..1000 { let _ = v.push(i); } }
fn eatt(t: FixedString<8>) { }
fn growt(t: &mut FixedString<8>) { t.clear(); let _ = t.push_str(\"zz\"); }
resource struct HS { d: &[u32] }
resource struct HB { d: &[u8] }
resource struct HT { d: &str }
";
    struct Owner {
        setup: &'static str,
        /// (view expression, its use with `X` for the view, holder type, value of the use)
        views: &'static [(&'static str, &'static str, &'static str, u64)],
        acts: &'static [&'static str],
    }
    let owners = [
        Owner {
            setup: "var v: FixedVec<u32, 1024> = FixedVec::new(); let _ = v.push(42);",
            views: &[
                ("v.as_slice()", "X[0]", "HS", 42),
                ("&v[0..1]", "X[0]", "HS", 42),
                ("id(v.as_slice())", "X[0]", "HS", 42),
                ("unsafe { v.as_slice() }", "X[0]", "HS", 42),
            ],
            acts: &[
                "for i in 0u32..1000 { let _ = v.push(i); }",
                "v.clear();",
                "eatv(v);",
                "growv(&mut v);",
            ],
        },
        Owner {
            setup: "var t: FixedString<8> = FixedString::new(); let _ = t.push_str(\"ab\");",
            views: &[
                ("t.as_str().as_bytes()", "X[0] as u32", "HB", 97),
                ("t.as_str()", "X.byte_len()", "HT", 2),
            ],
            acts: &[
                "let _ = t.push_str(\"zz\");",
                "t.clear();",
                "eatt(t);",
                "growt(&mut t);",
            ],
        },
    ];
    // (binding statements with `V` for the view and `H` for the holder type, the name to use)
    let binds = [
        ("let x = V;", "x"),
        ("let y = V; let x = y;", "x"),
        ("let h = H { d: V };", "h.d"),
        ("let h = H { d: V }; let x = h.d;", "x"),
        ("let h = H { d: V }; let p = &h; let x = p.d;", "x"),
        ("let h = H { d: V }; let h2 = h; let x = h2.d;", "x"),
        (
            "let h = H { d: V }; let h2 = h; let p = &h2; let x = p.d;",
            "x",
        ),
    ];
    // Where the binding, the action and the use sit (`B`, `A`, `U`).
    let places = [
        "B A return U;",
        "var r = 0u32; { B A r = U; } return r;",
        "var r = 0u32; if r == 0 { B A r = U; } return r;",
        "B { A } return U;",
        "B if U > 0 { A } return U;",
        "B for k in 0u32..1 { A } return U;",
    ];
    let mut failures = Vec::new();
    let mut n = 0;
    for o in &owners {
        for &(view, use_, holder, want) in o.views {
            for (bind, name) in binds {
                let b = bind.replace('V', view).replace('H', holder);
                let u = use_.replace('X', name);
                for place in places {
                    let prog = |act: &str| {
                        let body = place.replace('B', &b).replace('A', act).replace('U', &u);
                        format!("{PRE}#[entry] fn main() -> u32 {{ {} {body} }}", o.setup)
                    };
                    match run(&prog("")) {
                        Ok((got, _)) if got == want => {}
                        // A form the language does not take there (`unsafe { … }` in a field).
                        Err(d) if d.msg.contains("a view field takes a borrow") => continue,
                        r => failures.push(format!(
                            "accepted variant: {}: {:?}",
                            prog(""),
                            r.map(|x| x.0).map_err(|d| d.to_json())
                        )),
                    }
                    for act in o.acts {
                        n += 1;
                        let src = prog(act);
                        let rejected = match compile_with(&src, Candidate::A) {
                            Ok(m) => check(&m).is_err(),
                            Err(_) => true,
                        };
                        if !rejected {
                            failures.push(format!("accepted: {src}"));
                        }
                    }
                }
            }
        }
    }
    // Stage 1 (RFC-0007 section 11): the same view forms of growable storage (a `Vec`, an
    // element of one) are rejected bound every way, with no invalidating action at all.
    let growable: [(&str, &[(&str, &str)]); 2] = [
        (
            "var v: Vec<u32> = Vec::new(); v.push(42);",
            &[
                ("v.as_slice()", "HS"),
                ("&v[0..1]", "HS"),
                ("id(v.as_slice())", "HS"),
                ("unsafe { v.as_slice() }", "HS"),
            ],
        ),
        (
            "var vv: Vec<FixedString<8>> = Vec::new(); vv.push(FixedString::new());",
            &[
                ("vv[0].as_str().as_bytes()", "HB"),
                ("vv[0].as_str()", "HT"),
            ],
        ),
    ];
    for (setup, views) in growable {
        for (view, holder) in views {
            for (bind, _) in binds {
                let b = bind.replace('V', view).replace('H', holder);
                let src = format!("{PRE}#[entry] fn main() -> u32 {{ {setup} {b} return 0; }}");
                let d = err(&src);
                n += 1;
                // `unsafe { … }` is not a form a view field takes at all.
                if !d.msg.contains("stage 1") && !d.msg.contains("a view field takes a borrow") {
                    failures.push(format!("not a stage 1 rejection: {src}: {}", d.to_json()));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {n}:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(n > 500, "{n}");
}

/// The use-after-free programs found in review round 4 of PR #71 (h1–h13: a view of a `Vec` is
/// formed, then an index, a range bound or an argument in the same expression grows the `Vec`;
/// g1: a reference into a global `FixedVec` of resources while a callee pops and drops the
/// element; ctl: the direct index form). Stage 1 (RFC-0007 section 11) has no views into
/// growable storage, so each one is now a compile error.
#[test]
fn pr71_round4_reproducers_are_compile_errors() {
    const H: &str = "extern fn output(v: u32);
resource struct Scan { data: &[u32], at: u32 }
fn h(v: &mut Vec<u32>) -> u32 { for i in 0u32..100 { v.push(i); } return 0; }
fn hb(v: &mut Vec<u8>) -> u32 { for i in 0u32..100 { v.push(97u8); } return 1; }
fn f(a: &[u32]) -> u32 { return a[0]; }
";
    const V: &str = "var v: Vec<u32> = Vec::new(); v.push(42);";
    let cases: [(&str, String, &str); 15] = [
        (
            "ctl",
            format!("{H}#[entry] fn main() {{ {V} output(v[h(&mut v)]); }}"),
            "the index changes `v`",
        ),
        (
            "g1",
            "extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { output(1000 + c.id); }
global var G: FixedVec<Conn, 2> = FixedVec::new();
fn ch() { critical { let c = G.pop(); match c { Some(x) => {} None => {} } } }
#[entry] fn main() { critical { let _ = G.push(Conn { id: 7 }); let r = &G[0]; ch(); output(r.id); } }"
                .to_string(),
            // The RFC-0013 review fix sees first that `ch` may change `G` while `r` is held.
            "cannot borrow into|`G` is changed while `r` borrows it",
        ),
        (
            "h1",
            format!("{H}#[entry] fn main() {{ {V} let x = &v[0..h(&mut v) + 1]; output(x[0]); }}"),
            "stage 1",
        ),
        (
            "h2",
            format!("{H}#[entry] fn main() {{ {V} output(f(&v[0..h(&mut v) + 1])); }}"),
            "stage 1",
        ),
        (
            "h3",
            format!("{H}#[entry] fn main() {{ {V} for x in &v[0..h(&mut v) + 1] {{ output(x); }} }}"),
            "stage 1",
        ),
        (
            "h4",
            format!("{H}#[entry] fn main() {{ {V} output(v.as_slice()[h(&mut v)]); }}"),
            "stage 1",
        ),
        (
            "h5",
            format!("{H}#[entry] fn main() {{ {V} let x = v.as_slice()[h(&mut v)]; output(x); }}"),
            "stage 1",
        ),
        (
            "h6",
            format!(
                "{H}#[entry] fn main() {{ {V} if v.as_slice()[h(&mut v)] == 0 {{ output(1); }} else {{ output(2); }} }}"
            ),
            "stage 1",
        ),
        (
            "h7",
            format!(
                "{H}#[entry] fn main() {{ {V} var w: Vec<u32> = Vec::new(); w.push(v.as_slice()[h(&mut v)]); output(w[0]); }}"
            ),
            "stage 1",
        ),
        (
            "h8",
            format!("{H}#[entry] fn main() {{ {V} v.as_mut_slice()[h(&mut v)] = 5; output(v[0]); }}"),
            "stage 1",
        ),
        (
            "h9",
            format!("{H}#[entry] fn main() {{ {V} v.as_mut_slice()[h(&mut v)] += 5; output(v[0]); }}"),
            "stage 1",
        ),
        (
            "h10",
            format!(
                "{H}#[entry] fn main() {{ {V} let m = &mut v.as_mut_slice()[0..h(&mut v) + 1]; m[0] = 7; output(v[0]); }}"
            ),
            "stage 1",
        ),
        (
            "h11",
            format!(
                "{H}#[entry] fn main() {{ {V} for x in &mut v[0..h(&mut v) + 1] {{ *x = 7; }} output(v[0]); }}"
            ),
            "stage 1",
        ),
        (
            "h12",
            format!(
                "{H}#[entry] fn main() {{ {V} let s = Scan {{ data: &v[0..h(&mut v) + 1], at: 0 }}; output(s.data[0]); }}"
            ),
            "stage 1",
        ),
        (
            "h13",
            format!(
                "{H}#[entry] fn main() {{ var b: Vec<u8> = Vec::new(); b.push(98u8); match text::from_utf8(&b[0..hb(&mut b)]) {{ Ok(s) => {{ output(s.as_bytes()[0] as u32); }} Err(_) => {{ output(9); }} }} }}"
            ),
            "stage 1",
        ),
    ];
    for (name, src, want) in cases {
        let d = err(&src);
        assert_eq!(d.kind, "type", "{name}: {}", d.to_json());
        // An index or a range bound that changes what the view it indexes or slices borrows
        // (`v.as_slice()[h(&mut v)]`, `&v[0..h(&mut v) + 1]`) is rejected for that before the
        // stage 1 rule sees the view: the same shapes over a `FixedVec` were accepted and read
        // stale slots (value-scope loan fix).
        let index = name.starts_with('h')
            && (d
                .msg
                .contains("changes `v`, which the view it indexes borrows")
                || d.msg
                    .contains("changes `v`, which the view it slices borrows")
                || d.msg
                    .contains("changes `b`, which the view it slices borrows"));
        assert!(
            index || want.split('|').any(|w| d.msg.contains(w)),
            "{name}: {}",
            d.to_json()
        );
    }
}

/// RFC-0007 section 11 (stage 1): no reference or view may point into a `Vec`/`Map` buffer, or
/// into a collection whose elements are not plain data, however it is formed; a place inside
/// such storage is used at once, after everything else in the expression has run, or only next
/// to simple expressions that cannot change it.
#[test]
fn no_reference_or_view_into_collection_storage() {
    const PRE: &str = "struct P { x: u32 }
struct W { a: [u32; 4] }
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { }

fn wr(x: &mut u32) { *x = 1; }
fn rp(p: &P) -> u32 { return p.x; }
fn n(xs: &[u32]) -> u32 { return xs.len(); }
fn k(x: u32) -> u32 { return x; }
fn grow(v: &mut FixedVec<Vec<u32>, 2>) -> u32 { let _ = v.pop(); return 0; }
";
    const SETUP: &str = "var v: Vec<u32> = Vec::new(); v.push(1);
var ps: Vec<P> = Vec::new(); ps.push(P { x: 2 });
var ws: Vec<W> = Vec::new(); ws.push(W { a: [3u32; 4] });
var vv: Vec<Vec<u32>> = Vec::new(); vv.push(Vec::new());
var m: Map<u32, u32> = Map::new(); let _ = m.insert(1, 2);
var fc: FixedVec<Conn, 2> = FixedVec::new(); let _ = fc.push(Conn { id: 4 });
var fvv: FixedVec<Vec<u32>, 2> = FixedVec::new(); let _ = fvv.push(Vec::new());
var fs: Vec<FixedString<8>> = Vec::new(); fs.push(FixedString::new());";
    for (body, want) in [
        ("let r = &v[0]; return *r;", "cannot borrow into"),
        ("let r = &mut v[0]; *r = 3; return 0;", "cannot borrow into"),
        ("wr(&mut v[0]); return 0;", "cannot borrow into"),
        ("let r = &ps[0].x; return *r;", "cannot borrow into"),
        ("return n(&ws[0].a);", "cannot borrow into"),
        ("let r = &vv[0]; return r.len();", "cannot borrow into"),
        ("let r = &fc[0]; return r.id;", "cannot borrow into"),
        ("let r = &fvv[0]; return r.len();", "cannot borrow into"),
        ("return n(v.as_slice());", "stage 1"),
        ("return n(&v);", "stage 1"),
        ("for x in &v { } return 0;", "stage 1"),
        ("for x in &mut v { } return 0;", "stage 1"),
        ("for e in &m { } return 0;", "stage 1"),
        ("for c in &fc { } return 0;", "not plain data"),
        (
            "let s = fs[0].as_str(); return s.byte_len();",
            "cannot borrow into",
        ),
        ("let x = vv[0][k(0)]; return x;", "simple expression"),
        ("let x = ws[0].a[k(0)]; return x;", "simple expression"),
        ("vv[0].push(k(1)); return 0;", "simple expression"),
        ("return fvv[0][grow(&mut fvv)];", "the index changes `fvv`"),
        ("return fvv[0][k(0)];", "simple expression"),
        (
            "let x = vv[0][vv.len()]; vv[0].push(x); return 0;",
            "out of bounds",
        ),
    ] {
        let src = format!("{PRE}#[entry] fn main() -> u32 {{ {SETUP} {body} }}");
        let msg = match compile_with(&src, Candidate::A) {
            Ok(m) => match check(&m) {
                Ok(_) => run(&src).map(|_| String::new()).unwrap_or_else(|d| d.msg),
                Err(e) => e[0].msg.clone(),
            },
            Err(d) => d.msg,
        };
        assert!(msg.contains(want), "{body}: {msg}");
    }
    // A function returning a reference into a `Vec` is rejected where it is declared.
    let d = err(&format!(
        "{PRE}fn first(v: &Vec<u32>) -> &u32 {{ return &v[0]; }}\n#[entry] fn main() -> u32 {{ return 0; }}"
    ));
    assert!(d.msg.contains("cannot borrow into"), "{}", d.to_json());
}

/// What stage 1 offers instead: copies out (`v[i]`, `get`, `entry_at`, a plain-data struct
/// element bound or pushed), places written at once (`v[i] = …`, `vs[i].f += …`), element
/// methods with simple arguments (`vv[i].push(x)`), `swap`, and index expressions that may run
/// anything when the collection is reached by a plain path (they run before its buffer is read).
#[test]
fn collections_are_used_by_copy_and_by_place() {
    let src = "struct P { x: u32, y: u32 }
struct W { a: [u32; 4] }
fn g(v: &mut Vec<u32>) -> u32 { for i in 0u32..100 { v.push(i); } return 1; }
fn k(x: u32) -> u32 { return x; }
#[entry] fn main() -> u32 {
    var v: Vec<u32> = Vec::new(); v.push(5); v.push(6);
    let a = v[k(1)];
    v[0] += g(&mut v);
    var ps: Vec<P> = Vec::new(); ps.push(P { x: 1, y: 2 });
    let p = ps[0];
    ps.push(ps[0]);
    ps[1].y += p.x + 10;
    var ws: Vec<W> = Vec::new(); ws.push(W { a: [0u32; 4] });
    let i = 2u32;
    ws[0].a[i] = 7;
    ws[0].a[i + 1] += ws[0].a[i];
    var vv: Vec<Vec<u32>> = Vec::new(); vv.push(Vec::new()); vv.push(Vec::new());
    let x = 9u32;
    vv[1].push(x); vv[1].push(x + 1);
    vv.swap(0, 1);
    var m: Map<u32, P> = Map::new_unseeded();
    let _ = m.insert(3, P { x: 4, y: 5 });
    var e = 0u32;
    for j in 0..m.len() { match m.entry_at(j) { Some(en) => { e = en.key * 10 + en.value.y; } None => { } } }
    return a * 100000000 + v[0] * 1000000 + ps[1].y * 10000 + ws[0].a[3] * 1000 + vv[0][1] * 10 + vv[1].len() + e * 0 + (e - 35);
}";
    // a = 6; v[0] = 5 + 1; ps[1].y = 2 + 11 = 13; ws[0].a[3] = 7; vv[0] = [9, 10]; vv[1] empty;
    // e = 35.
    assert_eq!(
        ret(src),
        6 * 100000000 + 6 * 1000000 + 13 * 10000 + 7 * 1000 + 10 * 10
    );
    // An index that moves the collection is rejected (and would run first, so the place would
    // see the move).
    let d = err("resource struct S { v: Vec<u32> }
fn take(s: S) -> u32 { return 0; }
#[entry] fn main() -> u32 { var s = S { v: Vec::new() }; s.v.push(1); return s.v[take(s)]; }");
    assert!(
        d.msg.contains("moved") || d.msg.contains("the index changes `s`"),
        "{}",
        d.to_json()
    );
}

/// Review fix (ADR-0007, silently wrong): `clear`/`truncate` read the length once and dropped in
/// place, so a destructor that reached the same `global` FixedVec dropped an element twice or
/// leaked one. They now drop from the back like repeated `pop`: each element exactly once, and
/// elements a destructor pushes are dropped by the same call.
#[test]
fn clear_and_truncate_survive_reentrant_destructors() {
    const PRE: &str = "global var log: [u32; 16] = [0u32; 16];
global var n: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
global var G: FixedVec<Conn, 8> = FixedVec::new();
fn close(c: Conn) {
    critical { if n < 16 { log[n] = c.id; } n = n + 1; }
    if c.id == 1 { critical { G.clear(); } }
    if c.id == 3 { critical { let p = G.pop(); let _ = p; } }
    if c.id == 5 { critical { match G.push(Conn { id: 9 }) { Ok(_) => { } Err(x) => { let _ = x; } } } }
}
fn fill(k: u32) { critical { for i in 1..k + 1 { match G.push(Conn { id: i }) { Ok(_) => { } Err(x) => { let _ = x; } } } } }
fn logged() -> u32 { var r = 0u32; var i = 0u32; critical { while i < n { r = r * 10 + log[i]; i = i + 1; } } return r; }
";
    for (body, want) in [
        // The reviewed case (s1): the destructor of 1 clears G while G is being cleared.
        (
            "fill(2); var l = 0u32; critical { G.clear(); l = G.len(); } return logged() * 10 + l;",
            210,
        ),
        // truncate(1): 4, then 3, whose destructor pops and drops 2; 1 stays.
        (
            "fill(4); var l = 0u32; var f = 0u32; critical { G.truncate(1); l = G.len(); f = G[0].id; } return logged() * 100 + l * 10 + f;",
            43211,
        ),
        // 5 pushes 9 during `clear`: 9 is dropped by the same call; nothing is left.
        (
            "fill(6); var l = 0u32; critical { G.clear(); l = G.len(); } return logged() * 10 + l;",
            65943210,
        ),
    ] {
        let src = format!("{PRE}#[entry] fn main() -> u32 {{ {body} }}");
        assert_eq!(ret(&src), want, "{body}");
    }
}

/// Review follow-ups (ADR-0007 principle 3, accept safe code when cheap): a plain-data struct
/// element passed by value or as `&P` is a copy taken at that argument (a later argument may
/// grow the collection), and struct literals, enum variants of simple parts and empty-collection
/// constructors count as simple arguments next to a place in collection storage.
#[test]
fn element_copies_and_simple_constructors_as_arguments() {
    let src = "struct P { x: u32, y: u32 }
fn sum(p: P, k: u32) -> u32 { return p.x + p.y + k; }
fn rp(p: &P) -> u32 { return p.x; }
fn gp(v: &mut Vec<P>) -> u32 { for i in 0u32..100 { v.push(P { x: i, y: 0 }); } return 1000; }
#[entry] fn main() -> u32 {
    var ps: Vec<P> = Vec::new(); ps.push(P { x: 1, y: 2 });
    let a = sum(ps[0], 4);
    let b = sum(ps[0], gp(&mut ps));
    let c = rp(&ps[1]);
    var vp: Vec<Vec<P>> = Vec::new(); vp.push(Vec::new());
    vp[0].push(P { x: 5, y: 6 });
    var vo: Vec<Vec<Option<u32>>> = Vec::new(); vo.push(Vec::new());
    vo[0].push(Some(7)); vo[0].push(None);
    var vvv: Vec<Vec<Vec<u32>>> = Vec::new(); vvv.push(Vec::new());
    vvv[0].push(Vec::new()); vvv[0][0].push(8);
    var d = 0u32;
    match vo[0].get(0) { Some(o) => { match o { Some(x) => { d = x; } None => { } } } None => { } }
    return a * 1000000 + b + c * 100000 + vp[0][0].y * 10000 + d * 100 + vvv[0][0][0] + vo[0].len() * 0;
}";
    // a = 7; b = 1 + 2 + 1000; c = ps[1].x = 0; vp[0][0].y = 6; d = 7; vvv[0][0][0] = 8.
    assert_eq!(ret(src), 7 * 1000000 + 1003 + 6 * 10000 + 7 * 100 + 8);
    // `&mut` of an element is still a borrow, so it stays rejected.
    let d = err("struct P { x: u32 }
fn wp(p: &mut P) { p.x = 1; }
#[entry] fn main() -> u32 { var ps: Vec<P> = Vec::new(); ps.push(P { x: 0 }); wp(&mut ps[0]); return 0; }");
    assert!(
        d.msg.contains("cannot borrow into") || d.msg.contains("by its name or field"),
        "{}",
        d.to_json()
    );
}

/// RFC-0013 review, finding 1 (dangling view, native silently wrong): a view copied into a
/// holder's field through a `&mut` parameter (`o.data = s.data`) could come from a by-value
/// parameter or a local holder of a frame that ends first. The borrow check follows views only
/// where a holder is bound with `let`, so a stored view is assigned over only from a view field
/// of the same holder.
#[test]
fn a_stored_view_is_assigned_only_from_the_same_holder() {
    const H: &str = "extern fn output(v: u32);
resource struct Scan { data: &[u32], at: u32 }
resource struct Pair { a: &[u32], b: &[u32] }
fn smash() -> u32 { let z = [99u32; 8]; return z[1] + z[2]; }
";
    const MAIN: &str = "#[entry] fn main() -> u32 { let b = [2u32; 2]; var keep = Scan { data: &b, at: 0 }; fill(&mut keep); let q = smash(); return keep.data[0] + q; }";
    for (name, fns) in [
        // put_s1: the view of `fill`'s local array outlives `fill` through `keep`.
        (
            "put_s1",
            "fn put2(o: &mut Scan, s: Scan) { o.data = s.data; }
fn fill(o: &mut Scan) { let a = [7u32; 3]; put2(o, Scan { data: &a, at: 0 }); }",
        ),
        // put_mv: the same through a local the by-value holder was moved into.
        (
            "put_mv",
            "fn put2(o: &mut Scan, s: Scan) { let t = s; o.data = t.data; }
fn fill(o: &mut Scan) { let a = [7u32; 3]; put2(o, Scan { data: &a, at: 0 }); }",
        ),
        // From a borrowed holder: what it views need not outlive `o`'s owner.
        (
            "put_ref",
            "fn put2(o: &mut Scan, s: &Scan) { o.data = s.data; }
fn fill(o: &mut Scan) { let a = [7u32; 3]; let t = Scan { data: &a, at: 0 }; put2(o, &t); }",
        ),
        // Directly from a local holder of the frame that ends.
        (
            "put_local",
            "fn fill(o: &mut Scan) { let a = [7u32; 3]; let t = Scan { data: &a, at: 0 }; o.data = t.data; }",
        ),
        // Through `*o`.
        (
            "put_deref",
            "fn fill(o: &mut Scan) { let a = [7u32; 3]; let t = Scan { data: &a, at: 0 }; (*o).data = t.data; }",
        ),
    ] {
        let d = err(&format!("{H}{fns}\n{MAIN}"));
        assert!(
            d.msg
                .contains("assigns a stored view only from another view field of the same holder"),
            "{name}: {}",
            d.to_json()
        );
    }
    // Between two holders of one frame the borrow check would lose track as well.
    let d = err(&format!(
        "{H}#[entry] fn main() -> u32 {{ let a = [1u32; 2]; let b = [2u32; 2]; var s = Scan {{ data: &a, at: 0 }}; let t = Scan {{ data: &b, at: 0 }}; s.data = t.data; return s.data[0]; }}"
    ));
    assert!(d.msg.contains("same holder"), "{}", d.to_json());
    // Within one holder, and plain fields through `&mut`, are fine.
    let src = format!(
        "{H}fn sw(o: &mut Pair) {{ o.a = o.b; }}
fn adv(o: &mut Scan) {{ o.at = o.at + 1; }}
#[entry] fn main() -> u32 {{ let x = [1u32; 2]; let y = [5u32; 3]; var p = Pair {{ a: &x, b: &y }}; sw(&mut p); var s = Scan {{ data: &x, at: 0 }}; adv(&mut s); return p.a[0] + p.a.len() + s.at; }}"
    );
    assert_eq!(ret(&src), 5 + 3 + 1);
}

/// RFC-0013 review, finding 2 (read past the length, native silently wrong): a view of a `global
/// var` collection lent to a callee, or held across a call, while that callee (directly, through
/// its calls or a destructor) clears the collection: the view keeps the old length. A loan of a
/// mutable global may not reach a call that may name that global.
#[test]
fn a_loan_of_a_global_does_not_cross_a_call_that_may_change_it() {
    const H: &str = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
global var A: [u32; 4] = [0u32; 4];
resource struct Scan { data: &[u32], at: u32 }
fn bump() { critical { G.clear(); let _ = G.push(9); } }
fn via() { bump(); }
fn poke() { critical { A[3] = 7; } }
fn fill() { critical { let _ = G.push(1); let _ = G.push(2); let _ = G.push(3); let _ = G.push(4); } }
fn rd(s: &[u32]) -> u32 { return s[3]; }
";
    let main = |fns: &str, body: &str| {
        format!("{H}{fns}\n#[entry] fn main() -> u32 {{ fill(); critical {{ {body} }} return 0; }}")
    };
    for (name, src, what) in [
        // slen1: the callee clears `G` under its own view parameter.
        (
            "slen1",
            main(
                "fn f(s: &[u32]) -> u32 { bump(); return s[3]; }",
                "output(f(G.as_slice()));",
            ),
            "lent to `f`, which may itself change `G`",
        ),
        // slen2: the view inside a holder lent by reference.
        (
            "slen2",
            main(
                "fn f(sc: &Scan) -> u32 { bump(); return sc.data[3]; }",
                "let sc = Scan { data: G.as_slice(), at: 0 }; output(f(&sc));",
            ),
            "`G` is changed while `sc` borrows it",
        ),
        // Transitively, through another function.
        (
            "deep",
            main(
                "fn f(s: &[u32]) -> u32 { via(); return s[3]; }",
                "output(f(G.as_slice()));",
            ),
            "lent to `f`",
        ),
        // A view bound in the caller and held across the call.
        (
            "held",
            main("", "let s = G.as_slice(); bump(); output(s[3]);"),
            "`G` is changed while `s` borrows it",
        ),
        // A `for` loop over the global whose body calls the clearing function.
        (
            "for",
            main("", "for x in &G { bump(); output(x); }"),
            "the body may not change it",
        ),
        // A `&mut` view of a global array lent to a function that writes the array itself.
        (
            "array",
            main(
                "fn f(s: &mut [u32]) -> u32 { poke(); s[3] = 5; return s[3]; }",
                "output(f(&mut A));",
            ),
            "`A` is a `global var` lent to `f`",
        ),
    ] {
        let d = err(&src);
        assert!(d.msg.contains(what), "{name}: {}", d.to_json());
    }
    // A destructor that clears `G`, run at the end of a nested scope or by `let _ = c;`.
    for body in [
        "let s = G.as_slice(); { let c = Conn { id: 1 }; } output(s[3]);",
        "let s = G.as_slice(); let c = Conn { id: 1 }; let _ = c; output(s[3]);",
    ] {
        let src = main(
            "#[drop(close)] resource struct Conn { id: u32 }\nfn close(c: Conn) { bump(); }",
            body,
        );
        let d = err(&src);
        assert!(
            d.msg.contains("`G` is changed while `s` borrows it"),
            "{body}: {}",
            d.to_json()
        );
    }
    // Lending to a callee that never reaches `G`, or calling one after the view's last use, is
    // fine.
    let src = format!(
        "{H}#[entry] fn main() -> u32 {{ fill(); var t = 0u32; critical {{ t = rd(G.as_slice()); let s = G.as_slice(); let x = s[3]; bump(); t = t + x + G.len(); }} return t; }}"
    );
    assert_eq!(ret(&src), 4 + 4 + 1);
}

/// #168: `rand_seed` is the import the compiler adds for a seeded `Map`, so no item but that
/// extern may take the name: a function (with or without a `Map`; a local `fn rand_seed() -> u32`
/// used to reach the AArch64 backend, which typed the seed read from it), a global, a const or a
/// type. In a program and in a C library alike. The extern itself stays accepted
/// (`a_source_rand_seed_must_have_the_runtime_signature`).
#[test]
fn no_item_but_the_extern_may_be_named_rand_seed() {
    let map = "var m: Map<u32, u32> = Map::new(); let _ = m.insert(1u32, 2u32);";
    for item in [
        "fn rand_seed() -> u32 { return 7u32; }",
        "fn rand_seed() -> u64 { return 7u64; }",
        "global var rand_seed: u32 = 0u32;",
        "const rand_seed: u32 = 7u32;",
        "struct rand_seed { x: u32 }",
    ] {
        for body in [map, ""] {
            let src = format!("{item}\n#[entry] fn main() -> u32 {{ {body} return 0; }}");
            let d = err(&src);
            assert!(
                d.extra
                    .iter()
                    .any(|(k, v)| *k == "rule" && v == "runtime_import_name"),
                "{item}: {}",
                d.to_json()
            );
            let lib = format!(
                "// lib\n{item}\n#[cap(ui_thread)] #[export(\"f\")] pub fn f() -> u32 {{ {body} return 0; }}"
            );
            let d = onuri_interp::front::compile_library(&lib, Candidate::A).unwrap_err();
            assert!(
                d.extra
                    .iter()
                    .any(|(k, v)| *k == "rule" && v == "runtime_import_name"),
                "lib {item}: {}",
                d.to_json()
            );
        }
    }
}

/// #212: `cg-x64/tests/oracle/coll_map_model.onu` (random inserts, removes, gets and
/// `contains_key` on a `Map<u32, u32>` and a `Map<Pt, u32>`, growing and shrinking) gives exactly
/// what a model of the documented semantics gives: insertion order, and `remove` moves the last
/// entry into the hole (RFC-0007). With and without RFC-0013 §11.4's tight growth, which
/// rebuilds the index table on every growth (small maps only). The backends run the same program in their oracle
/// tests (`cg-x64/tests/oracle.rs`, `cg-a64/tests/oracle.rs`), natively with a random seed.
#[test]
fn map_operations_match_a_model() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cg-x64/tests/oracle/coll_map_model.onu"
    );
    let src = std::fs::read_to_string(path).unwrap();
    let mut cases: Vec<[u32; 3]> = vec![
        [1, 600, 16],
        [2, 900, 400],
        [3, 800, 64],
        [4, 300, 2000],
        [5, 0, 8],
        [6, 300, 1],
    ];
    let mut x = 0x2545_f491u32;
    for _ in 0..6 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        cases.push([x, 300 + x % 900, 1 + (x >> 12) % 700]);
    }
    for tight in [false, true] {
        let m = if tight {
            onuri_interp::front::borrowck::test_only_tight_growth(|| {
                compile_with(&src, Candidate::A)
            })
        } else {
            compile_with(&src, Candidate::A)
        }
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
        check(&m).unwrap_or_else(|e| panic!("{}", e[0].to_json()));
        // Tight growth rebuilds the index on every insert of a new key, O(len) each: only the
        // small maps.
        for c in cases.iter().filter(|c| !tight || c[2] <= 64) {
            let got = onuri_interp::interp::with_stack(|| {
                let mut vm =
                    Machine::new(&m, onuri_interp::host::TaskHost::new(c.to_vec())).unwrap();
                vm.run_entry()
                    .unwrap_or_else(|d| panic!("{c:?}: {}", d.to_json()));
                vm.host.output
            });
            let want = map_model(c[0], c[1], c[2]);
            assert_eq!(got.len(), want.len(), "{c:?} (tight growth: {tight})");
            if let Some(at) = got.iter().zip(&want).position(|(a, b)| a != b) {
                panic!(
                    "{c:?} (tight growth: {tight}): output {at} is {}, the model gives {}",
                    got[at], want[at]
                );
            }
        }
    }
}

/// `coll_map_model.onu`'s output from a model: a `Vec` of entries searched linearly, and
/// `swap_remove` for `remove`.
fn map_model(seed: u32, n: u32, space: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut m: Vec<(u32, u32)> = Vec::new();
    let pos = |m: &Vec<(u32, u32)>, k: u32| m.iter().position(|e| e.0 == k);
    let dump = |m: &Vec<(u32, u32)>, out: &mut Vec<u32>| {
        out.push(m.len() as u32);
        for e in m {
            out.extend([e.0, e.1]);
        }
    };
    let opt = |o: Option<u32>| o.map_or(0, |v| v + 1);
    let mut x = seed | 1;
    let space = space + 1;
    for i in 0..n {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let k = ((x >> 8) % space).wrapping_mul(2654435761);
        let r = x & 15;
        let kind = match ((i >> 8) % 3, r) {
            (0, 0..10) | (1, 0..3) | (2, 0..6) => 0,
            (0, 10..13) | (1, 3..13) | (2, 6..12) => 1,
            _ => 2,
        };
        out.push(match kind {
            0 => opt(match pos(&m, k) {
                Some(p) => Some(std::mem::replace(&mut m[p].1, i)),
                None => {
                    m.push((k, i));
                    None
                }
            }),
            1 => opt(pos(&m, k).map(|p| m.swap_remove(p).1)),
            _ if r == 15 => pos(&m, k).is_some() as u32,
            _ => opt(pos(&m, k).map(|p| m[p].1)),
        });
        if i & 127 == 127 {
            dump(&m, &mut out);
        }
    }
    let hits = (0..space)
        .filter(|j| pos(&m, j.wrapping_mul(2654435761)).is_some())
        .count();
    out.push(hits as u32);
    dump(&m, &mut out);
    m.clear();
    for j in 0..space {
        m.push((j, j));
    }
    out.push(space);
    dump(&m, &mut out);
    out.push(0);
    out
}

/// #212: the steps of a `Map::remove` do not grow with the map (it used to rebuild the whole
/// index, about 96 steps per entry), and `get` and `insert` cost what they cost before.
#[test]
fn map_remove_steps_do_not_grow_with_the_map() {
    let src = "extern fn input(i: u32) -> u32;
        #[entry] fn main() { let n = input(0); let mode = input(1);
            var m: Map<u32, u32> = Map::new(); var i = 0u32;
            while i < n { let _ = m.insert(i *% 2654435761, i); i = i + 1; }
            i = 0;
            while i < n { let k = i *% 2654435761;
                if mode == 1 { let _ = m.remove(&k); } else if mode == 2 { let _ = m.get(&k); }
                i = i + 1; } }";
    let m = module(src);
    let steps = |n: u32, mode: u32| {
        onuri_interp::interp::with_stack(|| {
            let mut vm =
                Machine::new(&m, onuri_interp::host::TaskHost::new(vec![n, mode])).unwrap();
            vm.step_limit = Some(u64::MAX);
            vm.run_entry().unwrap();
            vm.steps()
        })
    };
    // Steps of one remove (or get), over the inserts and the loop.
    let per = |n: u32, mode: u32| (steps(n, mode) - steps(n, 0)) / n as u64;
    let (small, large) = (per(100, 1), per(1600, 1));
    assert!(small < 400 && large < 400, "{small} {large}");
    assert!(large * 10 < small * 13, "{small} {large}");
    // Pinned: the counts of `insert` and `get` before #212.
    assert_eq!((steps(2000, 0), steps(2000, 2)), (672_877, 887_750));
}
