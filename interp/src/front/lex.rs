//! Lexer for the temporary surface syntax v0 (spec/syntax-v0.md section 2).

use crate::Diag;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    /// Value and optional type suffix (`500u32`).
    Int(i128, Option<String>),
    /// `1.5`, `2.0f32` (a fraction is required; no exponents in v0)
    /// (as f64, as f32, suffix): parsed from the text once per width
    Float(f64, f32, Option<String>),
    /// `b"…"` with `\r \n \t \\ \" \xNN` escapes
    Bytes(Vec<u8>),
    /// `"…"`: a text literal (RFC-0006 section 4.2), always valid UTF-8
    Str(String),
    Punct(&'static str),
    /// `'outer`: a loop label (RFC-0009)
    Label(String),
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
    /// Byte offsets of the token in the source, `start..end` (`Eof`: the source length).
    pub start: usize,
    pub end: usize,
    /// The 1-based byte column of `start` in its line (RFC-0013 §9: diagnostics name a column
    /// as well as a line).
    pub col: usize,
}

// Longest first, so `+%` wins over `+` and `+%=` over `+%`.
const PUNCTS: &[&str] = &[
    "+%=", "-%=", "*%=", "<<=", ">>=", "..=", "#![", "+=", "-=", "*=", "/=", "%=", "&=", "|=",
    "^=", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+%", "-%", "*%", "::", "#[", "<<", ">>",
    "..", "+", "-", "*", "/", "%", "=", "<", ">", "!", "&", "|", "^", "(", ")", "{", "}", "[", "]",
    ",", ";", ":", ".", "?",
];

/// Cut a `// comment`, but not a `//` inside a byte string or text literal.
fn strip_comment(raw: &str) -> &str {
    let b = raw.as_bytes();
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        if in_str {
            match b[i] {
                b'\\' => i += 1,
                b'"' => in_str = false,
                _ => {}
            }
        } else if b[i] == b'"' {
            in_str = true;
        } else if b[i..].starts_with(b"//") {
            return &raw[..i];
        }
        i += 1;
    }
    raw
}

/// A text literal starting after its `"` at byte `p` of `text`: the text and the byte after the
/// closing `"`. Escapes (RFC-0006 section 4.2): `\n \r \t \\ \" \0`, `\u{…}` (a scalar value, no
/// surrogates) and `\xNN` up to `\x7F`, so no escape can make the text invalid UTF-8.
fn text_lit(text: &str, mut p: usize, line: usize) -> Result<(String, usize), Diag> {
    let bad = |m: &str| Diag::new("parse", line, m.to_string());
    let mut out = String::new();
    loop {
        let Some(ch) = text[p..].chars().next() else {
            return Err(bad("unterminated text literal"));
        };
        p += ch.len_utf8();
        match ch {
            '"' => return Ok((out, p)),
            '\\' => {
                let Some(e) = text[p..].chars().next() else {
                    return Err(bad("unterminated text literal"));
                };
                p += e.len_utf8();
                out.push(match e {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '\\' => '\\',
                    '"' => '"',
                    '0' => '\0',
                    'x' => {
                        let v = text
                            .get(p..p + 2)
                            .filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
                            .and_then(|h| u8::from_str_radix(h, 16).ok())
                            .ok_or_else(|| bad("bad `\\x` escape"))?;
                        p += 2;
                        if v > 0x7F {
                            return Err(bad(
                                "`\\x` in a text literal goes up to `\\x7F`; write other characters with `\\u{…}`",
                            ));
                        }
                        v as char
                    }
                    'u' => {
                        let body = text[p..]
                            .strip_prefix('{')
                            .and_then(|r| r.split_once('}'))
                            .map(|(h, _)| h)
                            .filter(|h| {
                                (1..=6).contains(&h.len()) && h.bytes().all(|c| c.is_ascii_hexdigit())
                            })
                            .ok_or_else(|| bad("bad `\\u{…}` escape"))?;
                        p += body.len() + 2;
                        u32::from_str_radix(body, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .ok_or_else(|| {
                                bad("`\\u{…}` must be a Unicode scalar value (no surrogates, at most 10FFFF)")
                            })?
                    }
                    _ => return Err(bad("unknown escape in text literal")),
                });
            }
            c => out.push(c),
        }
    }
}

pub fn lex(src: &str) -> Result<Vec<Token>, Diag> {
    let mut out = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let line = i + 1;
        let text = strip_comment(raw);
        let b = text.as_bytes();
        // `raw` is a subslice of `src`: its byte offset there.
        let base = raw.as_ptr() as usize - src.as_ptr() as usize;
        let mut p = 0;
        while p < b.len() {
            let c = b[p] as char;
            let t0 = base + p;
            if c.is_whitespace() {
                p += 1;
            } else if text[p..].starts_with("b\"") {
                p += 2;
                let mut bytes = Vec::new();
                loop {
                    let Some(&ch) = b.get(p) else {
                        return Err(Diag::new("parse", line, "unterminated byte string"));
                    };
                    p += 1;
                    match ch {
                        b'"' => break,
                        b'\\' => {
                            let e = *b.get(p).ok_or_else(|| {
                                Diag::new("parse", line, "unterminated byte string")
                            })?;
                            p += 1;
                            bytes.push(match e {
                                b'r' => b'\r',
                                b'n' => b'\n',
                                b't' => b'\t',
                                b'\\' => b'\\',
                                b'"' => b'"',
                                b'x' => {
                                    let h = text
                                        .get(p..p + 2)
                                        .filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
                                        .and_then(|h| u8::from_str_radix(h, 16).ok());
                                    p += 2;
                                    h.ok_or_else(|| Diag::new("parse", line, "bad `\\x` escape"))?
                                }
                                _ => {
                                    return Err(Diag::new(
                                        "parse",
                                        line,
                                        "unknown escape in byte string",
                                    ));
                                }
                            });
                        }
                        _ => bytes.push(ch),
                    }
                }
                out.push(Token {
                    tok: Tok::Bytes(bytes),
                    line,
                    start: t0,
                    col: t0 - base + 1,
                    end: base + p,
                });
            } else if c == '\'' {
                let start = p + 1;
                p = start;
                while p < b.len() && ((b[p] as char).is_ascii_alphanumeric() || b[p] == b'_') {
                    p += 1;
                }
                if p == start {
                    return Err(Diag::new("parse", line, "expected a label name after `'`"));
                }
                out.push(Token {
                    tok: Tok::Label(text[start..p].to_string()),
                    line,
                    start: t0,
                    col: t0 - base + 1,
                    end: base + p,
                });
            } else if c == '"' {
                let (t, end) = text_lit(text, p + 1, line)?;
                p = end;
                out.push(Token {
                    tok: Tok::Str(t),
                    line,
                    start: t0,
                    col: t0 - base + 1,
                    end: base + p,
                });
            } else if c.is_ascii_alphabetic() || c == '_' {
                let start = p;
                while p < b.len() && ((b[p] as char).is_ascii_alphanumeric() || b[p] == b'_') {
                    p += 1;
                }
                out.push(Token {
                    tok: Tok::Ident(text[start..p].to_string()),
                    line,
                    start: t0,
                    col: t0 - base + 1,
                    end: base + p,
                });
            } else if c.is_ascii_digit() {
                let start = p;
                let hex = text[p..].starts_with("0x");
                if hex {
                    p += 2;
                }
                while p < b.len()
                    && ((b[p] as char).is_ascii_hexdigit() && hex
                        || (b[p] as char).is_ascii_digit()
                        || b[p] == b'_')
                {
                    p += 1;
                }
                // `1.5` is a float; `0..3` is an integer followed by `..`.
                if !hex
                    && b.get(p) == Some(&b'.')
                    && b.get(p + 1).is_some_and(|c| c.is_ascii_digit())
                {
                    p += 1;
                    while p < b.len() && ((b[p] as char).is_ascii_digit() || b[p] == b'_') {
                        p += 1;
                    }
                    let digits = text[start..p].replace('_', "");
                    let bad = || Diag::new("parse", line, format!("bad number `{digits}`"));
                    let v: f64 = digits.parse().map_err(|_| bad())?;
                    let vf: f32 = digits.parse().map_err(|_| bad())?;
                    let sstart = p;
                    while p < b.len() && (b[p] as char).is_ascii_alphanumeric() {
                        p += 1;
                    }
                    let suffix = (p > sstart).then(|| text[sstart..p].to_string());
                    out.push(Token {
                        tok: Tok::Float(v, vf, suffix),
                        line,
                        start: t0,
                        col: t0 - base + 1,
                        end: base + p,
                    });
                    continue;
                }
                let digits = text[start..p].replace('_', "");
                let v = if hex {
                    i128::from_str_radix(&digits[2..], 16)
                } else {
                    digits.parse::<i128>()
                }
                .map_err(|_| Diag::new("parse", line, format!("bad number `{digits}`")))?;
                let sstart = p;
                while p < b.len() && (b[p] as char).is_ascii_alphanumeric() {
                    p += 1;
                }
                let suffix = (p > sstart).then(|| text[sstart..p].to_string());
                out.push(Token {
                    tok: Tok::Int(v, suffix),
                    line,
                    start: t0,
                    col: t0 - base + 1,
                    end: base + p,
                });
            } else {
                let rest = &text[p..];
                let Some(pu) = PUNCTS.iter().find(|x| rest.starts_with(**x)) else {
                    return Err(Diag::new(
                        "parse",
                        line,
                        format!(
                            "unexpected character `{}`",
                            rest.chars().next().unwrap_or(c)
                        ),
                    ));
                };
                p += pu.len();
                out.push(Token {
                    tok: Tok::Punct(pu),
                    line,
                    start: t0,
                    col: t0 - base + 1,
                    end: base + p,
                });
            }
        }
    }
    let line = src.lines().count().max(1);
    let last = src
        .lines()
        .last()
        .map_or(0, |l| l.as_ptr() as usize - src.as_ptr() as usize);
    out.push(Token {
        tok: Tok::Eof,
        line,
        start: src.len(),
        end: src.len(),
        col: src.len().saturating_sub(last) + 1,
    });
    Ok(out)
}

/// The canonical token dump of `src`, which the Onuri lexer of the compiler litmus
/// (`litmus/compiler/lexer.onu`, ADR-0004) must reproduce byte for byte. One line per token:
///
/// ```text
/// <line> <start> <end> <kind>[ <payload>]
/// ```
///
/// `start`/`end` are byte offsets into the source. Kinds and payloads:
/// `ident NAME`, `label NAME` (without the `'`), `punct P`, `int VALUE[ SUFFIX]` (the value in
/// decimal), `float DIGITS[ SUFFIX]` (the literal's digits without `_`), `bytes HEX` and `str HEX`
/// (the decoded contents as lowercase hex, no payload when empty), and a final `eof`. A lexical
/// error replaces the whole dump with the single line `error <line> <message>`.
pub fn dump(src: &str) -> String {
    use std::fmt::Write;
    let toks = match lex(src) {
        Ok(t) => t,
        Err(d) => return format!("error {} {}\n", d.line, d.msg),
    };
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let mut out = String::new();
    for t in toks {
        let _ = write!(out, "{} {} {} ", t.line, t.start, t.end);
        let suffix = |s: &Option<String>| s.as_ref().map(|s| format!(" {s}")).unwrap_or_default();
        let _ = match &t.tok {
            Tok::Ident(n) => writeln!(out, "ident {n}"),
            Tok::Label(n) => writeln!(out, "label {n}"),
            Tok::Punct(p) => writeln!(out, "punct {p}"),
            Tok::Int(v, s) => writeln!(out, "int {v}{}", suffix(s)),
            Tok::Float(v, _, s) => {
                let lit = &src[t.start..t.end - s.as_ref().map_or(0, String::len)];
                let digits = lit.replace('_', "");
                debug_assert_eq!(digits.parse::<f64>().ok(), Some(*v));
                writeln!(out, "float {digits}{}", suffix(s))
            }
            Tok::Bytes(b) if b.is_empty() => writeln!(out, "bytes"),
            Tok::Bytes(b) => writeln!(out, "bytes {}", hex(b)),
            Tok::Str(s) if s.is_empty() => writeln!(out, "str"),
            Tok::Str(s) => writeln!(out, "str {}", hex(s.as_bytes())),
            Tok::Eof => writeln!(out, "eof"),
        };
    }
    out
}
