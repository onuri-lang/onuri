//! Criterion 2d groundwork (ADR-0010; ADR-0021 decision 4): the JS round
//! trip on Node.js through the generated shim, with the **checked** text
//! read of RFC-0011 §4.9. A JS string reaches Onuri as UTF-16 code units
//! (`read_units`, the shim's `TextIn::Units` copy), Onuri decodes it with
//! `text::utf16_to_utf8` (an `Err` with the UTF-16 index for a lone
//! surrogate, never a trap or a silent change), and writes it back as
//! `&str` (`textContent`, decoded by the fatal `TextDecoder` with
//! `ignoreBOM`). `i64` crosses as `BigInt` both ways.
//!
//! The program is Onuri source compiled by the frontend. Until the
//! frontend has RFC-0011's typed handles (`&JsValue`, `#[import(js…)]`,
//! the core lane's steps 2–3), its externs take handles as plain `i32`s and
//! the test gives their bindings (`Options::bindings`): this is the IR the
//! typed surface will lower to. The attack-list case A9 (lone surrogates)
//! is here. Prints `cg-wasm node roundtrip: PASS` when Node.js ran it.

mod common;

use cg_wasm::lower::{Binding, Options, lower};
use cg_wasm::shim::{ImportParam, JsOp, JsType, ShimExport, ShimImport, TextIn, generate};
use onuri_interp::front::{Candidate, compile_with};

const PROGRAM: &str = r#"
extern fn read_units(v: i32, p: *u16, cap: u32) -> i32;
extern fn set_text(el: i32, p: *u8, n: u32);
extern fn log64(x: i64);

// Reads the JS string `s` (checked), writes it to `el`'s text. Gives the
// UTF-8 length, -1 for a value that is not a string, -2 for a string longer
// than the buffer, or -1000 - i for a lone surrogate at UTF-16 index i.
#[export("echo")]
pub fn echo(el: i32, s: i32) -> i32 {
    var units = [0u16; 64];
    var bytes = [0u8; 192];
    let n = unsafe { read_units(s, addr_of(units[0]), 64) };
    if n < 0 { return -1; }
    if n > 64 { return -2; }
    match text::utf16_to_utf8(&units[0..n as u32], &mut bytes) {
        Ok(len) => {
            unsafe { set_text(el, addr_of(bytes[0]), len); }
            return len as i32;
        }
        Err(e) => { return -1000 - e.at as i32; }
    }
}

#[export("twice")]
pub fn twice(x: i64) -> i64 {
    log64(x);
    return x * 2;
}
"#;

fn options() -> Options {
    use ImportParam::{Str, Val};
    use JsType::*;
    Options {
        bindings: vec![
            Binding::TextIn {
                name: "read_units".into(),
                kind: TextIn::Units,
            },
            Binding::Js(ShimImport {
                wasm_name: "set_text".into(),
                op: JsOp::Set("textContent".into()),
                params: vec![Val(Handle), Str],
                result: None,
            }),
            Binding::Js(ShimImport {
                wasm_name: "log64".into(),
                op: JsOp::Call("console.log".into()),
                params: vec![Val(I64)],
                result: None,
            }),
        ],
        exports: vec![ShimExport {
            name: "echo".into(),
            params: vec![("el".into(), Handle), ("s".into(), Handle)],
            result: Some(I32),
        }],
        ..Options::default()
    }
}

const SCRIPT: &str = r#"
import {readFileSync} from "node:fs";
const at = f => new URL(f, import.meta.url);
const logged = [];
console.log = (...a) => { logged.push(a); };
const out = s => process.stdout.write(s + "\n");
const shim = await import(at("shim.mjs"));
await shim.default(readFileSync(at("m.wasm")));
const el = () => ({ text: null, set textContent(s) { this.text = s; } });
const corpus = JSON.parse(readFileSync(at("corpus.json"), "utf8"));
for (const s of corpus) {
  const e = el();
  const r = shim.echo(e, s);
  out(`E ${r}\t${e.text === s}\t${e.text === null}`);
}
// not a string: no coercion
for (const v of [5, {toString() { return "x"; }}, Symbol("s")]) {
  const e = el();
  out(`N ${shim.echo(e, v)}\t${e.text === null}`);
}
// W5: past 2^53, both ways
const big = 2n ** 60n + 1n;
out(`I ${shim.twice(big) === 2n * big}\t${logged.length === 1 && logged[0][1] === big && typeof logged[0][1] === "bigint"}`);
let rangeErr = false;
try { shim.twice(2n ** 64n); } catch (e) { rangeErr = e instanceof RangeError; }
let typeErr = false;
try { shim.twice(1); } catch (e) { typeErr = e instanceof TypeError; }
out(`B ${rangeErr}\t${typeErr}`);
out("DONE");
"#;

/// A JSON string with every non-ASCII UTF-16 unit escaped (so lone
/// surrogates survive).
fn json_units(u: &[u16]) -> String {
    let mut o = String::from("\"");
    for &c in u {
        match c {
            0x22 => o.push_str("\\\""),
            0x5c => o.push_str("\\\\"),
            0x20..=0x7e => o.push(c as u8 as char),
            c => o.push_str(&format!("\\u{c:04x}")),
        }
    }
    o.push('"');
    o
}

#[test]
fn round_trip_on_node() {
    let m = compile_with(PROGRAM, Candidate::A).unwrap();
    let l = lower(&m, &options()).unwrap();
    let shim = generate(&l.shim_spec(&[]).unwrap()).unwrap();
    // The A5 corpus (Android VALUES) with a leading U+FEFF, then lone
    // surrogates (A9), then a string one unit too long.
    let a5 = [
        "한글",
        "\u{FEFF}한글",
        "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}",
        "😀 𝄞 𠀀",
        "e\u{301} ñ Ω",
        "ㅎ",
        "하",
        "한",
        "한ㄱ",
        "한그",
        "",
        "plain",
    ];
    let mut cases: Vec<Vec<u16>> = a5.iter().map(|s| s.encode_utf16().collect()).collect();
    let lone: [(&[u16], i32); 5] = [
        (&[0x41, 0xD800, 0x42], 1),
        (&[0xDC00], 0),
        (&[0x61, 0xD83D], 1),
        (&[0xDC00, 0xD800], 0),
        (&[0x61, 0x62, 0xD800, 0xD800, 0xDC00], 2),
    ];
    cases.extend(lone.iter().map(|(u, _)| u.to_vec()));
    cases.push(vec![0x61; 65]);
    cases.push(vec![0x61; 64]);
    let json = format!(
        "[{}]",
        cases
            .iter()
            .map(|u| json_units(u))
            .collect::<Vec<_>>()
            .join(",")
    );
    let dir = common::work_dir("roundtrip");
    std::fs::write(dir.join("m.wasm"), &l.wasm).unwrap();
    std::fs::write(dir.join("shim.mjs"), &shim.js).unwrap();
    std::fs::write(dir.join("t.mjs"), SCRIPT).unwrap();
    std::fs::write(dir.join("corpus.json"), json).unwrap();
    let Some(out) = common::run(&dir, "t.mjs") else {
        common::skip("cg-wasm node roundtrip");
        return;
    };
    assert!(out.trim_end().ends_with("DONE"), "{out}");
    let e: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("E ")).collect();
    assert_eq!(e.len(), cases.len());
    // 2d: identical on the way back, UTF-8 length as Onuri counts it
    for (k, s) in a5.iter().enumerate() {
        assert_eq!(e[k], format!("{}\ttrue\tfalse", s.len()), "{s:?}");
    }
    // A9: the checked read reports the first lone surrogate's UTF-16 index
    // and writes nothing
    for (j, (_, at)) in lone.iter().enumerate() {
        assert_eq!(e[a5.len() + j], format!("{}\tfalse\ttrue", -1000 - at));
    }
    let n = a5.len() + lone.len();
    assert_eq!(e[n], "-2\tfalse\ttrue", "too long");
    assert_eq!(e[n + 1], "64\ttrue\tfalse", "fits exactly");
    let ns: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("N ")).collect();
    assert_eq!(ns, ["-1\ttrue"; 3]);
    assert!(out.lines().any(|l| l == "I true\ttrue"), "{out}");
    assert!(out.lines().any(|l| l == "B true\ttrue"), "{out}");
    println!("cg-wasm node roundtrip: PASS");
}
