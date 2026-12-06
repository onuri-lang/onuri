//! RFC-0006 text in the v0 frontend (candidate A): `&str` views, literals, validation, slicing,
//! lengths, equality, the no_heap boundary APIs and the A5 / S7 conformance tests.

use onuri_interp::check::check;
use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

fn run(src: &str) -> Result<Outcome, onuri_interp::Diag> {
    let m = compile_with(src, Candidate::A)?;
    check(&m).map_err(|e| e[0].clone())?;
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.run_entry()
}

fn ret(src: &str) -> u64 {
    match run(src).unwrap_or_else(|d| panic!("{}", d.to_json())) {
        Outcome::Returned(Val::Int { v, .. }) => v,
        o => panic!("{o:?}"),
    }
}

fn traps(src: &str) {
    match run(src) {
        Err(d) if d.kind == "trap" => {}
        o => panic!("expected a trap, got {o:?}"),
    }
}

fn rejected(src: &str) -> String {
    match compile_with(src, Candidate::A) {
        Ok(_) => panic!("compiled, but must be rejected:\n{src}"),
        Err(d) => d.msg,
    }
}

#[test]
fn literals_are_merged_read_only_globals() {
    let src = r#"
fn n(s: &str) -> u32 { return s.byte_len(); }
#[entry] fn main() -> u32 {
    let a = "한글";
    let b = "한글";
    return n(a) + n(b) + n("한글") + n("ok") + n("");
}"#;
    let m = compile_with(src, Candidate::A).unwrap();
    let lits: Vec<_> = m.globals.iter().filter(|g| g.bytes.is_some()).collect();
    assert_eq!(lits.len(), 3, "identical literals share one global");
    assert_eq!(lits[0].bytes.as_deref(), Some("한글".as_bytes()));
    assert_eq!(ret(src), 20);
}

#[test]
fn escapes() {
    assert_eq!(
        ret(r#"
#[entry] fn main() -> u32 {
    if "\u{D55C}\u{AE00}" != "한글" { return 1; }
    if "a\tb\n\r\\\"\0\x41\x7F".byte_len() != 10 { return 2; }
    let x = "// not a comment"; // a comment
    return x.byte_len();
}"#),
        16
    );
    for (lit, want) in [
        (r#""\u{D800}""#, "scalar value"),
        (r#""\u{110000}""#, "scalar value"),
        (r#""\xFF""#, "up to"),
        (r#""\q""#, "unknown escape"),
        (r#""\u{}""#, "bad `\\u"),
        (r#""open"#, "unterminated"),
    ] {
        let src = format!("#[entry] fn main() -> u32 {{ let s = {lit}; return s.byte_len(); }}");
        assert!(rejected(&src).contains(want), "{lit}: {}", rejected(&src));
    }
}

#[test]
fn lengths_are_named() {
    // L2: bytes and scalar values; text has no bare `len()`.
    assert_eq!(
        ret(r#"
#[entry] fn main() -> u32 {
    let s = "a한😀";
    let b = s.as_bytes();
    return s.byte_len() * 100 + s.count_scalars() * 10 + (b.len() - s.as_bytes().len());
}"#),
        830
    );
    let e = rejected(r#"#[entry] fn main() -> u32 { let s = "ab"; return s.len(); }"#);
    assert!(
        e.contains("byte_len()") && e.contains("count_scalars()"),
        "{e}"
    );
    let e = rejected(r#"fn f(s: &str) -> u32 { return s.len(); } #[entry] fn main() {}"#);
    assert!(e.contains("no `len()`"), "{e}");
    let e = rejected(r#"#[entry] fn main() -> u8 { let s = "ab"; return s[0]; }"#);
    assert!(e.contains("cannot be indexed"), "{e}");
    assert_eq!(
        ret(r#"#[entry] fn main() -> u8 { let s = "ab"; return s.as_bytes()[1]; }"#),
        b'b' as u64
    );
}

#[test]
fn slicing_by_byte_offset_traps_off_a_boundary() {
    let ok = r#"
fn mid(s: &str, a: u32, b: u32) -> &str { return &s[a..b]; }
#[entry] fn main() -> u32 {
    let s = "가나다";
    let t = &s[3..9];
    if t != "나다" { return 1; }
    if mid(s, 6, 9) != "다" { return 2; }
    if &s[0..0] != "" { return 3; }
    return t.byte_len();
}"#;
    assert_eq!(ret(ok), 6);
    for (a, b) in [(1, 3), (0, 4), (3, 2), (0, 10)] {
        traps(&format!(
            r#"#[entry] fn main() -> u32 {{ let s = "가나다"; let t = &s[{a}..{b}]; return t.byte_len(); }}"#
        ));
    }
    // A slice of a view parameter is checked too.
    traps(
        r#"fn cut(s: &str) -> u32 { let t = &s[0..2]; return t.byte_len(); }
#[entry] fn main() -> u32 { return cut("한"); }"#,
    );
}

#[test]
fn checked_get() {
    assert_eq!(
        ret(r#"
fn len_or(s: &str, a: u32, b: u32) -> u32 {
    match s.get(a..b) { Some(t) => { return t.byte_len(); } None => { return 99; } }
}
#[entry] fn main() -> u32 {
    let s = "x한y";
    var n = 0u32;
    if let Some(t) = s.get(1..4) { if t == "한" { n = n + 1; } }
    let o = s.get(0..2);
    match o { Some(_) => { n = n + 10; } None => { n = n + 100; } }
    return n * 1000 + len_or(s, 4, 5) * 10 + len_or(s, 5, 4) / 99 + len_or(s, 0, 9) / 99;
}"#),
        101_012
    );
}

#[test]
fn equality_is_byte_exact() {
    // A5: precomposed 한 (U+D55C) and conjoining jamo ᄒ ᅡ ᆫ (U+1112 U+1161 U+11AB) are different
    // text: different bytes, different lengths, never equal (no implicit normalization).
    let (pre, jamo) = ("\u{D55C}", "\u{1112}\u{1161}\u{11AB}");
    assert_eq!(
        ret(&format!(
            r#"
#[entry] fn main() -> u32 {{
    let pre = "\u{{D55C}}";
    let jamo = "\u{{1112}}\u{{1161}}\u{{11AB}}";
    if pre == jamo {{ return 1; }}
    if !(pre != jamo) {{ return 2; }}
    if pre != "{pre}" {{ return 3; }}
    if jamo != "{jamo}" {{ return 4; }}
    if "{pre}" == "{jamo}" {{ return 5; }}
    return pre.byte_len() * 1000 + jamo.byte_len() * 100 + pre.count_scalars() * 10 + jamo.count_scalars();
}}"#
        )),
        3913
    );
}

const VALIDATE: &str = r#"
// valid_up_to * 10 + error_len, or 1000 + scalar count when valid.
fn check(b: &[u8]) -> u32 {
    match text::from_utf8(b) {
        Ok(t) => { return 1000 + t.count_scalars(); }
        Err(e) => { return e.valid_up_to * 10 + (e.error_len as u32); }
    }
}
"#;

#[test]
fn from_utf8_validates_like_unicode_and_whatwg() {
    let cases: &[(&[u8], u64)] = &[
        (b"", 1000),
        ("한글 ok".as_bytes(), 1005),
        ("😀".as_bytes(), 1001),
        (b"\xEF\xBF\xBF\xF4\x8F\xBF\xBF", 1002), // U+FFFF, U+10FFFF
        (b"ab\x80", 21),                         // stray continuation byte
        (b"\xC0\x80", 1),                        // overlong NUL (Modified UTF-8 is not UTF-8)
        (b"\xC1\xBF", 1),                        // overlong
        (b"\xE0\x80\xAF", 1),                    // overlong 3-byte
        (b"\xF0\x8F\xBF\xBF", 1),                // overlong 4-byte
        (b"x\xED\xA0\x80", 11),                  // surrogate U+D800
        (b"\xF4\x90\x80\x80", 1),                // above U+10FFFF
        (b"\xF5\x80", 1),                        // never a lead byte
        (b"\xE2\x82", 0),                        // ends inside a sequence
        (b"ab\xF0\x9F\x98", 20),                 // ends inside a 4-byte sequence
        (b"\xE2\x28\xA1", 1),                    // bad second byte
        (b"\xF0\x9F\x28\x80", 2),                // bad third byte
        (b"\xF0\x9F\x98\x28", 3),                // bad fourth byte
    ];
    for (bytes, want) in cases {
        let mut src = String::from(VALIDATE);
        src.push_str(&format!(
            "#[entry] fn main() -> u32 {{ var b = [0u8; {}];\n",
            bytes.len().max(1)
        ));
        for (i, x) in bytes.iter().enumerate() {
            src.push_str(&format!("b[{i}] = {x}u8;\n"));
        }
        src.push_str(&format!("return check(&b[0..{}]); }}", bytes.len()));
        assert_eq!(ret(&src), *want, "{bytes:x?}");
        // The interpreter agrees with Rust's validator.
        let rust = match std::str::from_utf8(bytes) {
            Ok(s) => 1000 + s.chars().count() as u64,
            Err(e) => e.valid_up_to() as u64 * 10 + e.error_len().map_or(0, |n| n as u64),
        };
        assert_eq!(rust, *want, "{bytes:x?}");
    }
}

#[test]
fn from_utf8_is_a_zero_copy_view() {
    let src = r#"
#[entry] fn main() -> u32 {
    var buf = [0u8; 4];
    buf[0] = 0xEDu8; buf[1] = 0x95u8; buf[2] = 0x9Cu8; buf[3] = 0x21u8;
    let r = text::from_utf8(&buf);
    match r {
        Ok(t) => { if t == "한!" { return 1; } return 2; }
        Err(_) => { return 3; }
    }
}"#;
    assert_eq!(ret(src), 1);
    let m = compile_with(src, Candidate::A).unwrap();
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    vm.run_entry().unwrap();
    assert_eq!(vm.stats.byte_copies, 0);
    assert_eq!(vm.stats.heap_ops, 0);
}

#[test]
fn text_functions_and_fields() {
    assert_eq!(
        ret(r#"
resource struct Token { text: &str, at: u32 }
fn first_word(s: &str) -> &str {
    let b = s.as_bytes();
    var i = 0u32;
    while i < b.len() && b[i] != 32 { i = i + 1; }
    return &s[0..i];
}
fn bytes_of(s: &str) -> &[u8] { return s.as_bytes(); }
fn kw(s: &str) -> u32 {
    if s == "fn" { return 1; }
    if s == "let" { return 2; }
    return 0;
}
fn greet(x: u32) -> &str { return "hi"; }
#[entry] fn main() -> u32 {
    let src = "let x = 1";
    let w = first_word(src);
    let tok = Token { text: w, at: 0 };
    let lit = Token { text: "fn", at: 4 };
    let b = bytes_of(src);
    return kw(tok.text) * 1000 + kw(lit.text) * 100 + b.len() * 1 + tok.text.byte_len() * 10 + greet(1).byte_len();
}"#),
        2141
    );
}

#[test]
fn no_heap_code_uses_text() {
    assert_eq!(
        ret(r#"
#[cap(no_heap)]
fn count(b: &[u8]) -> u32 {
    match text::from_utf8(b) { Ok(t) => { return t.count_scalars(); } Err(_) => { return 0; } }
}
#[cap(no_heap)] #[entry] fn main() -> u32 {
    var u = [0u16; 2];
    u[0] = 0xD55Cu16; u[1] = 0xAE00u16;
    var out = [0u8; 6];
    match text::utf16_to_utf8(&u, &mut out) {
        Ok(n) => { if "한글" == unsafe { text::from_utf8_unchecked(&out[0..n]) } { return count(&out); } return 7; }
        Err(_) => { return 9; }
    }
}"#),
        2
    );
}

// --- Android boundary APIs (section 4.9) and the A5 tests ---------------------------------------

/// Builds a UTF-16 array `u` from `units` and runs `body`.
fn utf16_prog(units: &[u16], body: &str) -> String {
    let mut s = format!(
        "#[entry] fn main() -> u32 {{ var u = [0u16; {}];\n",
        units.len().max(1)
    );
    for (i, x) in units.iter().enumerate() {
        s.push_str(&format!("u[{i}] = {x}u16;\n"));
    }
    s.push_str(body);
    s.push('}');
    s
}

/// UTF-16 → UTF-8 → UTF-16 in the interpreter; returns 1000 + UTF-8 byte count when the round
/// trip is identical and the UTF-8 equals `expect`.
fn round_trip(units: &[u16], expect: &str) -> u64 {
    let n = units.len();
    let body = format!(
        r#"
    var b = [0u8; {cap8}];
    var back = [0u16; {cap16}];
    match text::utf16_to_utf8(&u[0..{n}], &mut b) {{
        Ok(m) => {{
            match text::from_utf8(&b[0..m]) {{
                Ok(t) => {{
                    if t != "{expect}" {{ return 2; }}
                    match text::utf8_to_utf16(t, &mut back) {{
                        Ok(k) => {{
                            if k != {n} {{ return 3; }}
                            var i = 0u32;
                            while i < k {{ if back[i] != u[i] {{ return 4; }} i = i + 1; }}
                            return 1000 + m;
                        }}
                        Err(_) => {{ return 5; }}
                    }}
                }}
                Err(_) => {{ return 6; }}
            }}
        }}
        Err(e) => {{ return 100 + e.at; }}
    }}
"#,
        cap8 = 3 * n.max(1),
        cap16 = n.max(1),
    );
    ret(&utf16_prog(units, &body))
}

#[test]
fn a5_utf16_round_trip_is_exact() {
    for s in [
        "",
        "ok",
        "한글",
        "\u{1112}\u{1161}\u{11AB}",      // conjoining jamo
        "한\u{1112}\u{1161}\u{11AB}",    // both forms side by side stay distinct
        "😀 a 𝄞 \u{10FFFF}",             // non-BMP: surrogate pairs
        "\u{FFFF}\u{E000}\u{D7FF}\u{0}", // edges around the surrogate range, and NUL
    ] {
        let units: Vec<u16> = s.encode_utf16().collect();
        assert_eq!(
            round_trip(&units, &s.escape_unicode().to_string()),
            1000 + s.len() as u64,
            "{s}"
        );
    }
}

#[test]
fn a5_ime_composition_sequence() {
    // A Korean IME composes 한글 one state at a time (ㅎ → 하 → 한, then ㄱ → 그 → 글); every
    // preedit state must cross the JNI boundary and come back unchanged.
    let states = ["ㅎ", "하", "한", "한ㄱ", "한그", "한글"];
    for s in states {
        let units: Vec<u16> = s.encode_utf16().collect();
        assert_eq!(round_trip(&units, s), 1000 + s.len() as u64, "{s}");
    }
}

#[test]
fn a5_non_bmp_is_one_scalar() {
    let units: Vec<u16> = "😀".encode_utf16().collect();
    assert_eq!(units.len(), 2);
    assert_eq!(
        ret(&utf16_prog(
            &units,
            r#"var b = [0u8; 6];
    match text::utf16_to_utf8(&u, &mut b) {
        Ok(n) => { match text::from_utf8(&b[0..n]) {
            Ok(t) => { return n * 10 + t.count_scalars(); }
            Err(_) => { return 1; } } }
        Err(_) => { return 2; }
    }"#
        )),
        41
    );
}

/// `text::utf16_to_utf8_lossy` (RFC-0011 section 4.9) against Rust's `String::from_utf16_lossy`:
/// 1000 + the byte count when the bytes are equal and are text, and what the strict function
/// says of the same units is checked beside it.
#[test]
fn utf16_lossy_replaces_each_lone_surrogate_and_nothing_else() {
    let cases: [&[u16]; 9] = [
        &[0x41, 0xD800],                   // lone high at the end
        &[0xD800, 0x41],                   // high without a low
        &[0xDC00, 0x41],                   // lone low
        &[0xD800, 0xD800, 0xDC00],         // a lone high, then a pair
        &[0xDBFF, 0xDFFF],                 // the last scalar, a pair
        &[0xDC00, 0xD800],                 // low then high: two lone ones
        &[0xD55C, 0xAE00, 0xD83D, 0xDE00], // Hangul and a pair: unchanged
        &[0xFEFF, 0x41],                   // a leading U+FEFF stays
        &[0xD800],
    ];
    for units in cases {
        let want = String::from_utf16_lossy(units);
        let mut check = String::new();
        for (i, b) in want.bytes().enumerate() {
            check.push_str(&format!("if b[{i}] != {b}u8 {{ return {}; }}\n", 100 + i));
        }
        let body = format!(
            r#"var b = [0u8; 16];
    match text::utf16_to_utf8_lossy(&u[0..{n}], &mut b) {{
        Ok(m) => {{
            if m != {len} {{ return 1; }}
            {check}
            match text::from_utf8(&b[0..m]) {{ Ok(_) => {{ return 1000 + m; }} Err(_) => {{ return 2; }} }}
        }}
        Err(_) => {{ return 3; }}
    }}"#,
            n = units.len(),
            len = want.len()
        );
        assert_eq!(
            ret(&utf16_prog(units, &body)),
            1000 + want.len() as u64,
            "{units:x?}"
        );
    }
    // Only `DstFull` can fail: three bytes of U+FFFD do not fit in two, and `at` is the unit.
    let full = r#"var b = [0u8; 3];
    match text::utf16_to_utf8_lossy(&u[0..2], &mut b) {
        Ok(n) => { return n; }
        Err(e) => { match e.kind {
            TranscodeErrorKind::Invalid => { return 1000 + e.at; }
            TranscodeErrorKind::DstFull => { return 2000 + e.at; } } }
    }"#;
    assert_eq!(ret(&utf16_prog(&[0x41, 0xD800], full)), 2001);
    // The strict function still refuses the same units.
    let strict = r#"var b = [0u8; 8];
    match text::utf16_to_utf8(&u[0..2], &mut b) { Ok(n) => { return n; } Err(e) => { return 1000 + e.at; } }"#;
    assert_eq!(ret(&utf16_prog(&[0x41, 0xD800], strict)), 1001);
}

#[test]
fn utf16_errors() {
    let prog = |units: &[u16], cap: usize| {
        utf16_prog(
            units,
            &format!(
                r#"var b = [0u8; {cap}];
    match text::utf16_to_utf8(&u[0..{}], &mut b) {{
        Ok(n) => {{ return n; }}
        Err(e) => {{ match e.kind {{
            TranscodeErrorKind::Invalid => {{ return 1000 + e.at; }}
            TranscodeErrorKind::DstFull => {{ return 2000 + e.at; }} }} }}
    }}"#,
                units.len()
            ),
        )
    };
    assert_eq!(
        ret(&prog(&[0x41, 0xD800], 8)),
        1001,
        "lone high surrogate at the end"
    );
    assert_eq!(
        ret(&prog(&[0xD800, 0x41], 8)),
        1000,
        "high surrogate without a low one"
    );
    assert_eq!(
        ret(&prog(&[0x41, 0x42, 0xDC00], 8)),
        1002,
        "lone low surrogate"
    );
    assert_eq!(ret(&prog(&[0x41, 0xD55C], 3)), 2001, "no room for 한");
    assert_eq!(
        ret(&prog(&[0xD83D, 0xDE00], 3)),
        2000,
        "no room for a 4-byte scalar"
    );
    assert_eq!(ret(&prog(&[0xD83D, 0xDE00], 4)), 4);
    // UTF-8 → UTF-16 needs room for both units of a pair.
    assert_eq!(
        ret(r#"#[entry] fn main() -> u32 { var d = [0u16; 2];
    match text::utf8_to_utf16("a😀", &mut d) { Ok(n) => { return n; } Err(e) => { return 100 + e.at; } } }"#),
        101
    );
}

#[test]
fn modified_utf8_decoder() {
    let prog = |bytes: &[u8]| {
        let mut s = format!(
            "#[entry] fn main() -> u32 {{ var m = [0u8; {}]; var d = [0u8; {}];\n",
            bytes.len().max(1),
            bytes.len().max(1)
        );
        for (i, x) in bytes.iter().enumerate() {
            s.push_str(&format!("m[{i}] = {x}u8;\n"));
        }
        s.push_str(&format!(
            r#"match text::from_mutf8(&m[0..{}], &mut d) {{
        Ok(n) => {{ match text::from_utf8(&d[0..n]) {{
            Ok(t) => {{ return n * 100 + t.count_scalars(); }}
            Err(_) => {{ return 7; }} }} }}
        Err(e) => {{ match e.kind {{
            TranscodeErrorKind::Invalid => {{ return 10000 + e.at; }}
            TranscodeErrorKind::DstFull => {{ return 20000 + e.at; }} }} }}
    }} }}"#,
            bytes.len()
        ));
        ret(&s)
    };
    assert_eq!(prog(b"a\xC0\x80b"), 303, "C0 80 is U+0000");
    assert_eq!(prog("한".as_bytes()), 301);
    // U+1F600 as a surrogate pair, each half encoded in 3 bytes (CESU-8 style): 6 bytes in, 4 out.
    assert_eq!(prog(b"\xED\xA0\xBD\xED\xB8\x80"), 401);
    assert_eq!(prog(b"a\x00"), 10001, "raw NUL");
    assert_eq!(prog(b"\xF0\x9F\x98\x80"), 10000, "4-byte form");
    assert_eq!(prog(b"x\xED\xA0\xBD"), 10001, "lone high surrogate");
    assert_eq!(prog(b"\xED\xB8\x80"), 10000, "lone low surrogate");
    assert_eq!(prog(b"\xC1\x81"), 10000, "overlong");
    assert_eq!(prog(b"\xE0\x81\x81"), 10000, "overlong 3-byte");
    assert_eq!(prog(b"ab\xE2\x82"), 10002, "truncated");
}

#[test]
fn c_strings() {
    let prog = |bytes: &[u8]| {
        let mut s = format!(
            "#[entry] fn main() -> u32 {{ var m = [0u8; {}];\n",
            bytes.len().max(1)
        );
        for (i, x) in bytes.iter().enumerate() {
            s.push_str(&format!("m[{i}] = {x}u8;\n"));
        }
        s.push_str(&format!(
            r#"match CStr::from_bytes_with_nul(&m[0..{}]) {{
        Ok(c) => {{ match text::from_utf8(c.to_bytes()) {{
            Ok(t) => {{ if t == "가" {{ return 1; }} return 1000 + t.byte_len(); }}
            Err(_) => {{ return 2; }} }} }}
        Err(e) => {{ match e {{
            CStrError::NoNul => {{ return 3; }}
            CStrError::InteriorNul(at) => {{ return 100 + at; }} }} }}
    }} }}"#,
            bytes.len()
        ));
        ret(&s)
    };
    assert_eq!(prog(b"\xEA\xB0\x80\x00"), 1);
    assert_eq!(prog(b"ab\x00"), 1002);
    assert_eq!(prog(b"\x00"), 1000);
    assert_eq!(prog(b"ab"), 3);
    assert_eq!(prog(b""), 3);
    assert_eq!(prog(b"a\x00b\x00"), 101);
    assert_eq!(
        prog(b"\xFF\x00"),
        2,
        "a C string is bytes; text still needs validation"
    );
    let e = rejected(r#"fn f(c: &CStr) -> u32 { return c.len(); } #[entry] fn main() {}"#);
    assert!(e.contains("to_bytes"), "{e}");
    let e =
        rejected(r#"fn f(c: &CStr) -> u32 { let t: &str = c; return 0; } #[entry] fn main() {}"#);
    assert!(!e.is_empty());
    let e = rejected(
        r#"fn g(s: &str) -> u32 { return s.byte_len(); }
fn f(c: &CStr) -> u32 { return g(c); } #[entry] fn main() {}"#,
    );
    assert!(e.contains("expected `&str`, found `&CStr`"), "{e}");
}

// --- S7 conformance: bytes and text are different types ------------------------------------------

#[test]
fn s7_no_safe_path_from_bytes_to_text() {
    // As written in RFC-0006 4.4: these must not compile …
    for body in [
        "let t: &str = buf;",
        "let t: &str = &buf[0..4];",
        "let t: &str = b\"GET \";",
        "let t = unsafe { text::from_utf8_unchecked(&buf) }; let u = text::from_utf8_unchecked(&buf);",
    ] {
        let src = format!("#[entry] fn main() {{ var buf = [0u8; 4]; {body} }}");
        rejected(&src);
    }
    // … nor passing bytes where text is expected.
    let e = rejected(
        r#"fn f(s: &str) -> u32 { return s.byte_len(); }
#[entry] fn main() -> u32 { var buf = [0u8; 4]; return f(&buf); }"#,
    );
    assert!(e.contains("text::from_utf8") && e.contains("S7"), "{e}");
    let e = rejected(
        r#"fn f(s: &str) -> u32 { return s.byte_len(); }
fn g(b: &[u8]) -> u32 { return f(b); }
#[entry] fn main() {}"#,
    );
    assert!(e.contains("expected `&str`, found `&[u8]`"), "{e}");
    let e = rejected(
        r#"#[entry] fn main() { var buf = [0u8; 4]; let t = text::from_utf8_unchecked(&buf); }"#,
    );
    assert!(e.contains("unsafe"), "{e}");
    // … and `text::from_utf8(&buf)` does.
    assert_eq!(
        ret(r#"#[entry] fn main() -> u32 { var buf = [0u8; 4];
    match text::from_utf8(&buf) { Ok(t) => { return t.byte_len(); } Err(_) => { return 9; } } }"#),
        4
    );
    // The result is must-use (RFC-0005 S4).
    for stmt in [
        "text::from_utf8(&buf);",
        "let s = \"ab\"; s.get(0..1);",
        "CStr::from_bytes_with_nul(&buf);",
    ] {
        let e = rejected(&format!(
            "#[entry] fn main() {{ var buf = [0u8; 4]; {stmt} }}"
        ));
        assert!(e.contains("must be used"), "{stmt}: {e}");
    }
}

#[test]
fn s7_text_and_bytes_never_compare() {
    for cmp in [
        r#""GET" == buf"#,
        r#"buf == "GET""#,
        r#""GET" != b"GET""#,
        r#""GET" == s.as_bytes()"#,
        r#"s == &buf[0..3]"#,
    ] {
        let src = format!(
            "#[entry] fn main() -> bool {{ var buf = [0u8; 3]; let s = \"GET\"; return {cmp}; }}"
        );
        let e = rejected(&src);
        assert!(e.contains("text") && e.contains("S7"), "{cmp}: {e}");
    }
}

#[test]
fn s7_no_mut_bytes_from_mut_str() {
    let progs = [
        // passing `&mut str` on as `&mut [u8]`
        "fn g(b: &mut [u8]) { b[0] = 0xFFu8; } fn f(s: &mut str) { g(s); }",
        "fn g(b: &mut [u8]) { b[0] = 0xFFu8; } fn f(s: &mut str) { g(&mut s[0..1]); }",
        // `as_bytes()` is read-only
        "fn g(b: &mut [u8]) { b[0] = 0xFFu8; } fn f(s: &mut str) { g(s.as_bytes()); }",
        "fn f(s: &mut str) { let b = s.as_bytes(); b[0] = 0xFFu8; }",
        // and text has no element writes
        "fn f(s: &mut str) { s[0] = 0xFFu8; }",
        "fn f(s: &mut str) -> &mut [u8] { return s.as_bytes(); }",
    ];
    for p in progs {
        rejected(&format!("{p} #[entry] fn main() {{ }}"));
    }
}

#[test]
fn views_of_text_are_borrow_checked() {
    for body in [
        // the view from `from_utf8` borrows `buf` while it is used
        "let r = text::from_utf8(&buf); buf[0] = 1u8; match r { Ok(t) => { return t.byte_len(); } Err(_) => { return 0; } }",
        "match text::from_utf8(&buf) { Ok(t) => { buf[0] = 1u8; return t.byte_len(); } Err(_) => { return 0; } }",
        "let b = unsafe { text::from_utf8_unchecked(&buf) }; buf[0] = 1u8; return b.byte_len();",
    ] {
        let e = rejected(&format!(
            "#[entry] fn main() -> u32 {{ var buf = [0u8; 4]; {body} }}"
        ));
        assert!(e.contains("buf"), "{body}: {e}");
    }
    // After the last use, the bytes may change again.
    assert_eq!(
        ret(r#"#[entry] fn main() -> u32 { var buf = [0u8; 4];
    var n = 0u32;
    match text::from_utf8(&buf) { Ok(t) => { n = t.byte_len(); } Err(_) => { } }
    buf[0] = 0xFFu8;
    match text::from_utf8(&buf) { Ok(t) => { return 0; } Err(e) => { return n * 10 + e.valid_up_to; } } }"#),
        40
    );
    // A view-holding value cannot outlive its borrow by being stored, returned or reassigned.
    for p in [
        "fn f(b: &[u8]) -> Result<&str, Utf8Error> { return text::from_utf8(b); }",
        "struct S { r: Option<&str> }",
        "fn f(b: &[u8]) { var r = text::from_utf8(b); }",
        "fn f(s: &str) { let o: Option<&str> = Some(s); }",
    ] {
        rejected(&format!("{p} #[entry] fn main() {{ }}"));
    }
    // An annotated binding is fine (still a borrow of `s`).
    assert_eq!(
        ret(
            r#"#[entry] fn main() -> u32 { let s = "ab"; let x: Option<&str> = s.get(0..1);
    match x { Some(t) => { return t.byte_len(); } None => { return 0; } } }"#
        ),
        1
    );
    // A static literal borrows nothing.
    assert_eq!(
        ret(
            r#"#[entry] fn main() -> u32 { let o: Option<&str> = Some("abc");
    match o { Some(t) => { return t.byte_len(); } None => { return 0; } } }"#
        ),
        3
    );
}

#[test]
fn text_is_candidate_a_only_and_unsized() {
    let e = onuri_interp::front::compile_with(
        r#"#[entry] fn main() -> u32 { let s = "ab"; return 0; }"#,
        Candidate::B,
    )
    .unwrap_err()
    .msg;
    assert!(e.contains("candidate A"), "{e}");
    let e = rejected("fn f(s: str) { } #[entry] fn main() { }");
    assert!(e.contains("unsized"), "{e}");
}

#[test]
fn rodata_stores_are_rejected_by_the_verifier() {
    // The verifier is the guard: no backend faults on such a store (on mps2-an385, flash at
    // address 0 is writable SSRAM).
    let prog = |body: &str| {
        format!(
            "onuri.ir 0\nrodata @s: [u8; 3] = b\"a\\x00b\"\nentry\nfn @main() -> u8 {{\n^entry:\n  %p = global.addr @s\n  %i = const u32 2\n  %e = elem.addr %p, %i\n{body}\n  %v = load %e\n  ret %v\n}}\n"
        )
    };
    let m = onuri_interp::parse::parse(&prog("")).unwrap();
    assert_eq!(m.globals[0].bytes.as_deref(), Some(&b"a\x00b"[..]));
    let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
    assert_eq!(
        vm.run_entry().unwrap(),
        Outcome::Returned(Val::Int {
            v: b'b' as u64,
            signed: false,
            bits: 8
        })
    );
    for body in [
        "  %z = const u8 7\n  store %e, %z",
        "  %z = const u8 7\n  atomic.store %e, %z, relaxed, system",
        "  %z = const u8 7\n  %o = atomic.rmw add %e, %z, relaxed, system",
        "  %t = stack.alloc [u8; 3]\n  %n = const u32 1\n  copy.bytes %p, %t, %n",
    ] {
        let m = onuri_interp::parse::parse(&prog(body)).unwrap();
        let e = onuri_interp::check::verify(&m).unwrap_err();
        assert!(e[0].msg.contains("read-only"), "{body}: {}", e[0].msg);
        assert!(Machine::new(&m, EmbeddedHost::new(0)).is_err(), "{body}");
    }
    // Reading from rodata into other memory is fine.
    let ok = prog("  %t = stack.alloc [u8; 3]\n  %n = const u32 1\n  copy.bytes %t, %p, %n");
    onuri_interp::check::verify(&onuri_interp::parse::parse(&ok).unwrap()).unwrap();
    // The type must match the bytes.
    let bad = onuri_interp::parse::parse("onuri.ir 0\nrodata @s: [u8; 2] = b\"abc\"\n").unwrap();
    assert!(onuri_interp::check::verify(&bad).is_err());
    assert!(onuri_interp::parse::parse("onuri.ir 0\nrodata @s: [u8; 1] = b\";\"\n").is_err());
}

#[test]
fn text_library_names_are_reserved() {
    for item in [
        "struct Utf8Error { a: u32 }",
        "struct TranscodeError { a: u32 }",
        "enum TranscodeErrorKind { A }",
        "enum CStrError { A }",
        "fn text() { }",
    ] {
        let e = rejected(&format!("{item} #[entry] fn main() {{ let s = \"x\"; }}"));
        assert!(e.contains("reserved by the text library"), "{item}: {e}");
    }
}

#[test]
fn for_over_chars() {
    // RFC-0009's closed iterable list gains `s.chars()`: one Unicode scalar value (as `u32`) per
    // iteration, stepping 1 to 4 bytes.
    assert_eq!(
        ret(r#"
#[entry] fn main() -> u32 {
    var n = 0u32;
    var last = 0u32;
    for c in "a한😀\u{1112}\u{1161}".chars() { n += 1; last = c; }
    var skip = 0u32;
    for c in "xyz".chars() { if c == 0x79 { continue; } if c == 0x7A { break; } skip += c; }
    var bytes = 0u32;
    let s = "한";
    for b in s.as_bytes() { bytes += b as u32; }
    var sum = 0u32;
    for c in s.chars() { sum += c; }
    return (n * 0x100000 + last) ^ (skip << 24) ^ (sum - 0xD55C) ^ ((bytes - 0xED - 0x95 - 0x9C) << 28);
}"#),
        (5 * 0x100000 + 0x1161) ^ (0x78 << 24)
    );
    let e = rejected(r#"#[entry] fn main() { let s = "ab"; for b in s { } }"#);
    assert!(e.contains("chars()"), "{e}");
    let e = rejected(
        r#"#[entry] fn main() { var buf = [0u8; 2];
    match text::from_utf8(&buf) { Ok(t) => { for c in t.chars() { buf[0] = 1u8; } } Err(_) => { } } }"#,
    );
    assert!(e.contains("buf"), "{e}");
}

#[test]
fn try_and_must_use_through_rfc_0005() {
    // RFC-0006 4.4: `text::from_utf8(&buf)?` compiles; the view borrows `buf`.
    let src = r#"
fn len(b: &[u8]) -> Result<u32, Utf8Error> { let t = text::from_utf8(b)?; return Ok(t.byte_len()); }
fn scalars(b: &[u8]) -> Result<u32, Utf8Error> { return Ok(text::from_utf8(b)?.count_scalars()); }
#[entry] fn main() -> u32 {
    var buf = [0xEAu8; 3];
    buf[1] = 0xB0u8; buf[2] = 0x80u8;
    var r = 0u32;
    match len(&buf) { Ok(n) => { r = n; } Err(_) => { r = 9; } }
    match scalars(&buf) { Ok(n) => { r = r * 10 + n; } Err(_) => { r = 9; } }
    buf[1] = 0x41u8;
    match scalars(&buf) { Ok(n) => { return 0; } Err(e) => { return r * 100 + e.valid_up_to * 10 + (e.error_len as u32); } }
}"#;
    assert_eq!(ret(src), 3101);
    let e = rejected(
        "fn f(b: &mut [u8]) -> Result<u32, Utf8Error> { let t = text::from_utf8(b)?; b[0] = 1u8; return Ok(t.byte_len()); } #[entry] fn main() {}",
    );
    assert!(e.contains("`b` is changed while `t` borrows it"), "{e}");
    // A bound but unused result is an error too (S4); `let _ =` discards it on purpose.
    for stmt in [
        "let r = text::from_utf8(&buf);",
        "var u = [0u16; 1]; let r = text::utf16_to_utf8(&u, &mut buf);",
    ] {
        let e = rejected(&format!(
            "#[entry] fn main() {{ var buf = [0u8; 4]; {stmt} }}"
        ));
        assert!(e.contains("must be used"), "{stmt}: {e}");
    }
    assert!(
        run("#[entry] fn main() { var buf = [0u8; 4]; let _ = text::from_utf8(&buf); }").is_ok()
    );
}

/// RFC-0006 text inside an RFC-0003 a2 `async fn`: a task keeps plain values, owned resources
/// and views of text literals across `await`. A literal is read-only static data, so a view of
/// it (a copy, `as_bytes`, a slice of it) stays valid while the task is suspended; any other view
/// borrows something and cannot be used after an `await`.
#[test]
fn text_in_async_fn() {
    let src = r#"
global var ticks: u32 = 0u32;
global var out: u32 = 0u32;
fn later(w: Waker) -> Option<u32> {
    ticks = ticks + 1u32;
    if ticks < 3u32 { return None; }
    return Some(ticks);
}
#[tasks(1)] async fn t(k: u32) {
    let n0 = "한글 ok".byte_len();
    let x = await later();
    let y = await later();
    let s = "한글 ok";
    if s == "한글 ok" { out = n0 + x + y + k; }
    out = out + s.count_scalars();
}
#[entry] fn main() -> u32 {
    t::start(0, 100u32);
    var done = false;
    var n = 0u32;
    while !done { done = t::poll(0, Waker { slot: 0, gen: 1 }); n = n + 1u32; }
    return out * 10u32 + n;
}
"#;
    // 9 + 3 + 4 + 100 + 5 scalars, done on the third poll.
    assert_eq!(ret(src), 1213);
    let e = rejected("#[tasks(1)] async fn t(s: &str) { }");
    assert!(e.contains("cannot hold a borrow"), "{e}");
}

/// A task whose leaf really suspends (`None` on every other poll, so each `await` resumes from
/// the task state) and returns `out`; the task gets `k`.
fn suspending(k: u32, body: &str) -> String {
    format!(
        "global var out: u32 = 0u32;
global var tk: u32 = 0u32;
global var g0: u32 = 1u32;
fn off(k: u32) -> u32 {{ return k + 1u32; }}
fn one(w: Waker) -> Option<u32> {{ tk = tk + 1u32; if tk % 2u32 == 1u32 {{ return None; }} return Some(1u32); }}
fn kw() -> &str {{ return \"fn\"; }}
fn pick(k: u32, t: &str) -> &str {{ if k == 0u32 {{ return \"lit\"; }} return t; }}
#[tasks(1)] async fn t(k: u32) {{ {body} }}
#[entry] fn main() -> u32 {{ t::start(0, {k}u32); var d = false; while !d {{ d = t::poll(0, Waker {{ slot: 0, gen: 1 }}); }} return out; }}"
    )
}

/// Views of text literals live across `await`: the literal, copies of it, its bytes, slices of
/// it at offsets known only at run time (kept in the task state), in loops and after several
/// suspensions. Each result is the one the same body gives without suspending.
#[test]
fn literal_views_live_across_await() {
    for (k, body, want) in [
        // A literal view, a copy of it, its bytes and a copy of those.
        (
            0,
            "let s = \"hi\"; let x = await one(); if s == \"hi\" { out = x; }",
            1,
        ),
        (
            0,
            "let s = \"hi\"; let u = s; let x = await one(); out = u.byte_len() + x;",
            3,
        ),
        (
            0,
            "let s = \"hi\"; let b = s.as_bytes(); let x = await one(); out = b.len() + (b[1] as u32) + x;",
            108,
        ),
        (
            0,
            "let s = \"hi\"; let b = s.as_bytes(); let c = b; let x = await one(); out = c.len() + x;",
            3,
        ),
        // Used in a loop that suspends on every iteration.
        (
            0,
            "let s = \"hi\"; let b = s.as_bytes(); var i = 0u32; while i < 2u32 { let x = await one(); out = out + b.len() + x; i = i + 1u32; }",
            6,
        ),
        // Non-ASCII text, two suspensions in a row.
        (
            0,
            "let s = \"한글 ok\"; let x = await one(); let y = await one(); out = s.count_scalars() * 100u32 + s.byte_len() + x + y;",
            511,
        ),
        // A slice at a run-time offset; changing the offset afterwards does not move it.
        (
            1,
            "let s = \"hello\"; var a = k; let u = &s[a..4u32]; a = 0u32; let x = await one(); if u == \"ell\" { out = u.byte_len() * 10u32 + x; }",
            31,
        ),
        (
            2,
            "let s = \"hello\"; var a = k; let u = &s[a..4u32]; a = 0u32; let x = await one(); if u == \"ll\" { out = u.byte_len() * 10u32 + x; }",
            21,
        ),
        // Offsets that come from a call and from a global (changed before the `await`).
        (
            0,
            "let s = \"hello\"; let u = &s[off(k)..4u32]; let x = await one(); if u == \"ell\" { out = u.byte_len() * 10u32 + x; }",
            31,
        ),
        (
            0,
            "let s = \"hello\"; let u = &s[g0..off(3u32)]; g0 = 3u32; let x = await one(); if u == \"ell\" { out = u.byte_len() * 10u32 + x; }",
            31,
        ),
        // A slice of a slice, then its bytes.
        (
            1,
            "let s = \"abcdef\"; let u = &s[k..5u32]; let v = &u[1u32..3u32]; let b = v.as_bytes(); let x = await one(); out = (b[0] as u32) * 1000u32 + (b[1] as u32) + x;",
            99101,
        ),
        // A new slice on every iteration, each used after its own `await`.
        (
            0,
            "let s = \"abc\"; var i = 0u32; while i < 3u32 { let u = &s[i..i + 1u32]; let x = await one(); out = out * 10u32 + (u.as_bytes()[0] as u32) - 96u32 + x - 1u32; i = i + 1u32; }",
            123,
        ),
        // The view is bound before an `if` whose block suspends.
        (
            3,
            "let s = \"xyz\"; if k == 3u32 { let x = await one(); out = s.byte_len() + x; }",
            4,
        ),
        // Unreachable straight through (after `return` or `break`): never runs.
        (
            0,
            "let s = \"ab\"; out = 7u32; return; let x = await one(); out = s.byte_len() + x;",
            7,
        ),
        (
            0,
            "let s = \"ab\"; while true { out = 3u32; break; let x = await one(); out = s.byte_len() + x; }",
            3,
        ),
        // Bound again after the `await` (shadowing, also inside an `if`).
        (
            0,
            "let s = \"a\"; let x = await one(); let s = \"bbb\"; out = s.byte_len() + x;",
            4,
        ),
        (
            0,
            "let s = \"a\"; let x = await one(); if x == 1u32 { let s = \"bbbb\"; out = s.byte_len() + x; }",
            5,
        ),
    ] {
        let src = suspending(k, body);
        assert_eq!(ret(&src), want, "{body}");
        // The same body without suspending.
        let straight = src.replace("if tk % 2u32 == 1u32", "if false");
        assert_eq!(ret(&straight), want, "{body} (not suspending)");
    }
    // The task state keeps only plain values: the slice offset (a `u32`), never a pointer.
    let m = onuri_interp::front::compile_with(
        &suspending(
            1,
            "let s = \"hello\"; let u = &s[k..4u32]; let x = await one(); out = u.byte_len() + x;",
        ),
        Candidate::A,
    )
    .unwrap();
    let g = m.globals.iter().find(|g| g.name == "@t.tasks").unwrap();
    assert!(!format!("{:?}", g.ty).contains("Ptr"), "{:?}", g.ty);
}

/// Views that are not provably of a literal stay rejected after an `await`: views of the task's
/// own bytes, and any view that comes out of a call (even one that can only return literals:
/// provenance is not followed through calls), including one that is a literal on some paths
/// and an argument on others.
#[test]
fn other_views_are_rejected_across_await() {
    for body in [
        "let s = kw(); let x = await one(); out = s.byte_len() + x;",
        "let s = \"hi\"; let t = pick(k, s); let x = await one(); out = t.byte_len() + x;",
        "var b = [104u8; 4]; let r = text::from_utf8(&b); let x = await one(); match r { Ok(v) => { out = v.byte_len(); } Err(e) => { } }",
        "var b = [104u8; 4]; let v = &b[0..2]; let x = await one(); out = v.len() + x;",
        "var b = [104u8; 4]; match text::from_utf8(&b) { Ok(v) => { let w = v; } Err(e) => { } } let s = kw(); let u = &s[0..1]; let x = await one(); out = u.byte_len() + x;",
        // A slice of a call's result, and a copy of one: still not a literal.
        "let s = kw(); let u = s; let x = await one(); out = u.byte_len() + x;",
        "let s = kw(); let b = s.as_bytes(); let x = await one(); out = b.len() + x;",
        // Unreachable straight through, but rejected all the same.
        "let s = kw(); out = 7u32; return; let x = await one(); out = s.byte_len() + x;",
    ] {
        let e = rejected(&suspending(0, body));
        assert!(e.contains("after an `await`"), "{body}: {e}");
    }
}
