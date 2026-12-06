//! ADR-0042 decision 10: the frontend's limits that keep compiling bounded, as compile errors
//! (never an abort): the values a const holds and the size of a type.

use onuri_interp::front::consts::CONST_LEAVES_LIMIT;
use onuri_interp::front::lower::TYPE_NODES_LIMIT;
use onuri_interp::front::{Candidate, compile_with};

fn rule(src: &str) -> Option<String> {
    match compile_with(src, Candidate::A) {
        Ok(_) => None,
        Err(d) => Some(
            d.extra
                .iter()
                .find(|(k, _)| *k == "rule")
                .map_or_else(|| d.to_json(), |(_, v)| v.clone()),
        ),
    }
}

fn const_of(ty: &str, init: &str) -> String {
    format!(
        "extern fn output(v: u32);\nconst T: {ty} = {init};\n#[entry]\nfn main() {{\n    output(T[3] as u32);\n}}\n"
    )
}

#[test]
fn a_const_holds_at_most_the_limit_of_values() {
    let n = CONST_LEAVES_LIMIT;
    assert_eq!(
        rule(&const_of(&format!("[u32; {n}]"), &format!("[7; {n}]"))),
        None
    );
    let m = n + 1;
    assert_eq!(
        rule(&const_of(&format!("[u32; {m}]"), &format!("[7; {m}]"))).as_deref(),
        Some("const_too_large")
    );
    // The review's bomb (6.5 GB in 8.8 s), a byte array that aborted at once, and nested
    // arrays: each is counted in full before anything is folded.
    for (ty, init) in [
        ("[u32; 16000000]", "[7; 16000000]"),
        ("[u8; 2000000000]", "[7; 2000000000]"),
        ("[[u32; 4000]; 4000]", "[[7; 4000]; 4000]"),
    ] {
        assert_eq!(
            rule(&const_of(ty, init)).as_deref(),
            Some("const_too_large"),
            "{ty}"
        );
    }
}

/// `S0 { a: u8, b: u8 }`, `Si { a: S(i-1), b: S(i-1) }` up to `S(d-1)`, and a local of it.
fn nested(d: usize) -> String {
    let mut s = String::from("extern fn output(v: u32);\nstruct S0 { a: u8, b: u8 }\n");
    for i in 1..d {
        s += &format!("struct S{i} {{ a: S{}, b: S{} }}\n", i - 1, i - 1);
    }
    s + "#[entry]\nfn main() {\n    output(1);\n}\n"
}

#[test]
fn a_type_has_at_most_the_limit_of_parts() {
    // `S(i)` has 2^(i+2) - 1 parts: `S12` is the largest under the limit of 2^14.
    assert_eq!(TYPE_NODES_LIMIT, 1 << 14);
    assert_eq!(rule(&nested(13)), None);
    assert_eq!(rule(&nested(14)).as_deref(), Some("type_too_large"));
    // The review's depth 20 (37.8 s and 2.4 GB in `oir check`) fails at the first type past
    // the limit, at once.
    let t = std::time::Instant::now();
    assert_eq!(rule(&nested(21)).as_deref(), Some("type_too_large"));
    assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
}
