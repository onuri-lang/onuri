//! Lexer for the temporary surface syntax v0 (spec/syntax-v0.md section 2).

use crate::Diag;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    /// Value and optional type suffix (`500u32`).
    Int(i128, Option<String>),
    Punct(&'static str),
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

// Longest first, so `+%` wins over `+`.
const PUNCTS: &[&str] = &[
    "#![", "->", "==", "!=", "<=", ">=", "&&", "||", "+%", "-%", "*%", "::", "#[", "<<", ">>",
    "..", "+", "-", "*", "/", "%", "=", "<", ">", "!", "&", "|", "^", "(", ")", "{", "}", "[", "]",
    ",", ";", ":", ".",
];

pub fn lex(src: &str) -> Result<Vec<Token>, Diag> {
    let mut out = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let line = i + 1;
        let text = raw.split("//").next().unwrap();
        let b = text.as_bytes();
        let mut p = 0;
        while p < b.len() {
            let c = b[p] as char;
            if c.is_whitespace() {
                p += 1;
            } else if c.is_ascii_alphabetic() || c == '_' {
                let start = p;
                while p < b.len() && ((b[p] as char).is_ascii_alphanumeric() || b[p] == b'_') {
                    p += 1;
                }
                out.push(Token {
                    tok: Tok::Ident(text[start..p].to_string()),
                    line,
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
                });
            } else {
                let rest = &text[p..];
                let Some(pu) = PUNCTS.iter().find(|x| rest.starts_with(**x)) else {
                    return Err(Diag::new(
                        "parse",
                        line,
                        format!("unexpected character `{c}`"),
                    ));
                };
                out.push(Token {
                    tok: Tok::Punct(pu),
                    line,
                });
                p += pu.len();
            }
        }
    }
    let line = src.lines().count().max(1);
    out.push(Token {
        tok: Tok::Eof,
        line,
    });
    Ok(out)
}
