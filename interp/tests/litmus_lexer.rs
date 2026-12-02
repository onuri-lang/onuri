//! The compiler litmus (ADR-0004, graduation criterion 3): `litmus/compiler/lexer.onu`, a lexer
//! for the Onuri source syntax written in Onuri, tokenizes every `.onu` file in the repository
//! with output identical to the Rust lexer (`front::lex::dump`), on the interpreter and as a
//! native x86-64 executable. A few inputs with lexical errors must be reported identically too.

use std::path::{Path, PathBuf};

use onuri_interp::front::{Candidate, compile_with, lex::dump};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;
use onuri_interp::ir::Module;

/// A floor on the `.onu` files found, so a broken walk can't pass with few files (203 when
/// this gate was set). Every file is checked; the floor only has to stay below the real count.
const MIN_FILES: usize = 150;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Every `.onu` file under `dir`, skipping hidden directories (`.git`, worktrees) and `target`.
fn onu_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap().to_string_lossy();
        if p.is_dir() {
            if !name.starts_with('.') && name != "target" {
                onu_files(&p, out);
            }
        } else if name.ends_with(".onu") {
            out.push(p);
        }
    }
}

/// Inputs beyond the repository's files: every lexical error the Rust lexer reports, and edge
/// cases of its line, comment, literal and number handling.
const EXTRA: &[(&str, &str)] = &[
    ("err-unterminated-bytes", "let a = b\"abc\n"),
    ("err-unterminated-bytes-escape", "let a = b\"abc\\"),
    ("err-bytes-bad-x", "let a = b\"\\xG0\";"),
    ("err-bytes-short-x", "let a = b\"\\x4"),
    ("err-bytes-unknown-escape", "let a = b\"\\q\";"),
    ("err-bytes-unicode-escape", "let a = b\"\\u{41}\";"),
    ("err-label", "fn f() {\n    break ';\n}\n"),
    ("err-unterminated-text", "let s = \"abc // not a comment\n"),
    ("err-text-high-x", "let s = \"\\x80\";"),
    ("err-text-bad-x", "let s = \"\\xZZ\";"),
    ("err-text-bad-u", "let s = \"\\u{}\";"),
    ("err-text-u-too-long", "let s = \"\\u{1234567}\";"),
    // A backslash at the end of a CRLF line: only `\r\n` ends the line, so the escape is cut off.
    ("err-crlf-escape", "let a = b\"x\\\r\nb\"\n"),
    ("err-text-u-not-hex", "let s = \"\\u{12g}\";"),
    ("err-text-u-no-brace", "let s = \"\\u0041\";"),
    ("err-text-surrogate", "let s = \"\\u{D800}\";"),
    ("err-text-too-big", "let s = \"\\u{110000}\";"),
    ("err-text-unknown-escape", "let s = \"\\a\";"),
    ("err-text-non-ascii-escape", "let s = \"\\한\";"),
    ("err-hex-empty", "let x = 0x;"),
    ("err-hex-underscore", "let x = 0x_u8;"),
    (
        "err-int-overflow",
        "let x = 170141183460469231731687303715884105728;",
    ),
    (
        "err-int-overflow-long",
        "let x = 1_000_000_000_000_000_000_000_000_000_000_000_000_000;",
    ),
    (
        "err-hex-overflow",
        "let x = 0x80000000000000000000000000000000;",
    ),
    (
        "err-hex-overflow-long",
        "let x = 0x1_0000_0000_0000_0000_0000_0000_0000_0000;",
    ),
    ("err-char", "let x = 1 @ 2;"),
    ("err-hash", "# x"),
    ("err-backtick", "let `x` = 1;"),
    ("err-unicode-char", "let 한 = 1;"),
    ("err-nbsp", "let\u{a0}x = 1;"),
    ("err-dollar-after-ok-lines", "fn a() {}\nfn b() {}\n$\n"),
    (
        "ok-numbers",
        "0 007 1_000 0xFF 0xffu8 0x0 500u32 2.0f32 1_0.2_5 0..3 0..=3 1.x 5abc \
         0x1.5 170141183460469231731687303715884105727 \
         000170141183460469231731687303715884105727 0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF \
         0x0000_7FFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF 1.5_ 3_u8",
    ),
    (
        "ok-operators",
        "+%= -%= *%= <<= >>= ..= #![a] += -= *= /= %= &= |= ^= -> => == != <= >= && || \
         +% -% *% :: #[b] << >> .. + - * / % = < > ! & | ^ ( ) { } [ ] , ; : . ? a/b",
    ),
    (
        "ok-strings",
        "b\"\" \"\" b\"GET \\r\\n\\t\\\\\\\"\\x00\\xFF\" \"\\n\\r\\t\\\\\\\"\\0\\x41\\x7F\" \
         \"한글 ok\" \"\\u{AC00}\\u{41}\\u{7FF}\\u{10FFFF}\\u{1F600}\" b\"한\" \"a//b\" b\"//\"",
    ),
    ("ok-labels", "'outer: loop { break 'outer; } 'a_1 '_"),
    (
        "ok-comments",
        "// whole line\nx // tail \"quoted\"\n\"//\" // after\n///\n",
    ),
    ("ok-crlf", "fn main() {\r\n    let s = \"a\";\r\n}\r\n"),
    ("ok-cr-alone", "a\rb\r"),
    ("ok-cr-in-text", "\"a\rb\""),
    ("ok-whitespace", "\ta\x0bb\x0cc  \n\n\n"),
    ("ok-empty", ""),
    ("ok-only-newline", "\n"),
    ("ok-no-trailing-newline", "fn f() {}"),
    ("ok-ident-then-text", "ab\"x\" b \"y\" b\"z\""),
];

/// The Rust lexer's dump and the input bytes of every case, named.
fn cases() -> Vec<(String, String)> {
    let mut files = Vec::new();
    onu_files(&root(), &mut files);
    let mut out: Vec<(String, String)> = files
        .iter()
        .map(|p| {
            let name = p.strip_prefix(root()).unwrap().display().to_string();
            (name, std::fs::read_to_string(p).unwrap())
        })
        .collect();
    assert!(
        out.len() >= MIN_FILES,
        "only {} .onu files found (at least {MIN_FILES} expected)",
        out.len()
    );
    eprintln!("{} .onu files in the repository", out.len());
    out.extend(EXTRA.iter().map(|(n, s)| (n.to_string(), s.to_string())));
    out
}

fn lexer() -> Module {
    let src = std::fs::read_to_string(root().join("litmus/compiler/lexer.onu")).unwrap();
    compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("lexer.onu: {}", d.to_json()))
}

fn input(src: &str) -> Vec<u32> {
    src.bytes().map(u32::from).collect()
}

fn text(out: &[u32]) -> String {
    let bytes: Vec<u8> = out
        .iter()
        .map(|&v| u8::try_from(v).expect("the lexer outputs bytes"))
        .collect();
    String::from_utf8(bytes).expect("the dump is UTF-8")
}

/// The first differing line of two dumps, for the failure message.
fn first_diff(want: &str, got: &str) -> String {
    let (w, g): (Vec<_>, Vec<_>) = (want.lines().collect(), got.lines().collect());
    let i = (0..w.len().max(g.len()))
        .find(|&i| w.get(i) != g.get(i))
        .unwrap_or(0);
    format!(
        "line {}: rust {:?}, onuri {:?}",
        i + 1,
        w.get(i).copied().unwrap_or("<end>"),
        g.get(i).copied().unwrap_or("<end>")
    )
}

fn check(results: Vec<(String, String, String)>, how: &str) {
    let n = results.len();
    let errors = results
        .iter()
        .filter(|(_, w, _)| w.starts_with("error "))
        .count();
    let fails: Vec<String> = results
        .iter()
        .filter(|(_, want, got)| want != got)
        .map(|(name, want, got)| format!("{name}: {}", first_diff(want, got)))
        .collect();
    assert!(
        fails.is_empty(),
        "{how}: {} of {n} inputs differ from the Rust lexer:\n{}",
        fails.len(),
        fails.join("\n")
    );
    eprintln!("{how}: {n} inputs ({errors} with lexical errors) match the Rust lexer");
}

#[test]
fn extra_cases_cover_every_lexical_error() {
    let errors: Vec<String> = EXTRA
        .iter()
        .map(|(_, s)| dump(s))
        .filter(|d| d.starts_with("error "))
        .collect();
    let kinds = [
        "unterminated byte string",
        "bad `\\x` escape",
        "unknown escape in byte string",
        "expected a label name",
        "unterminated text literal",
        "goes up to `\\x7F`",
        "bad `\\u{…}` escape",
        "must be a Unicode scalar value",
        "unknown escape in text literal",
        "bad number",
        "unexpected character",
    ];
    for k in kinds {
        assert!(errors.iter().any(|e| e.contains(k)), "no case for `{k}`");
    }
    for (name, s) in EXTRA {
        assert_eq!(
            name.starts_with("err-"),
            dump(s).starts_with("error "),
            "{name}"
        );
    }
}

#[test]
fn dump_format() {
    assert_eq!(
        dump("let x = 0xFFu8; // c\r\n'a: b\"\\n\" \"\" 1_0.5f32 +%="),
        "1 0 3 ident let\n1 4 5 ident x\n1 6 7 punct =\n1 8 14 int 255 u8\n1 14 15 punct ;\n\
         2 22 24 label a\n2 24 25 punct :\n2 26 31 bytes 0a\n2 32 34 str\n\
         2 35 43 float 10.5 f32\n2 44 47 punct +%=\n2 47 47 eof\n"
    );
    assert_eq!(dump("\"\\u{1}"), "error 1 unterminated text literal\n");
}

#[test]
fn lexer_on_the_interpreter_matches_rust() {
    let m = lexer();
    let cases = cases();
    // The interpreter recurses once per IR call; run the inputs on a few big-stack threads.
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk = cases.len().div_ceil(workers);
    let results: Vec<(String, String, String)> = std::thread::scope(|s| {
        let handles: Vec<_> = cases
            .chunks(chunk)
            .map(|part| {
                let m = &m;
                std::thread::Builder::new()
                    .stack_size(onuri_interp::interp::STACK_BYTES)
                    .spawn_scoped(s, move || {
                        part.iter()
                            .map(|(name, src)| {
                                let mut vm = Machine::new(m, TaskHost::new(input(src))).unwrap();
                                if let Err(d) = vm.run_entry() {
                                    panic!("{name}: {}", d.to_json());
                                }
                                (name.clone(), dump(src), text(&vm.host.output))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap()
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    check(results, "interpreter");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn lexer_on_x86_64_matches_rust() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let elf = cg_x64::lower::lower(&lexer()).expect("lexer.onu lowers to x86-64");
    let path = std::env::temp_dir().join(format!("onuri-litmus-lexer-{}", std::process::id()));
    std::fs::write(&path, elf).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let results = cases()
        .into_iter()
        .map(|(name, src)| {
            let out = Command::new(&path)
                .args(input(&src).iter().map(u32::to_string))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name}: {:?} {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            let got: Vec<u32> = String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(|l| l.parse().unwrap())
                .collect();
            let want = dump(&src);
            (name, want, text(&got))
        })
        .collect();
    std::fs::remove_file(&path).unwrap();
    check(results, "x86-64");
}
