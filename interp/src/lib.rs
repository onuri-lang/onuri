//! Onuri IR v0 reference interpreter and capability checker (spec/ir-v0.md).
//! Standard library only: no third-party crates (CONSTITUTION 2.1).

pub mod bench;
pub mod check;
pub mod front;
pub mod host;
pub mod interp;
pub mod ir;
pub mod jni_host;
pub mod native_activity;
pub mod parse;
pub mod pilot;
pub mod stage1;
pub mod stage2;
pub mod web;

/// A structured diagnostic (CONSTITUTION 4.4). Rendered as one JSON object.
#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub kind: &'static str,
    pub msg: String,
    pub line: usize,
    pub extra: Vec<(&'static str, String)>,
}

impl Diag {
    pub fn new(kind: &'static str, line: usize, msg: impl Into<String>) -> Self {
        Diag {
            kind,
            msg: msg.into(),
            line,
            extra: Vec::new(),
        }
    }
    pub fn with(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.extra.push((key, value.into()));
        self
    }
    pub fn to_json(&self) -> String {
        let mut s = format!(
            "{{\"error\": \"{}\", \"msg\": \"{}\", \"line\": {}",
            self.kind,
            esc(&self.msg),
            self.line
        );
        for (k, v) in &self.extra {
            s.push_str(&format!(", \"{}\": \"{}\"", k, esc(v)));
        }
        s.push('}');
        s
    }
}

pub fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
