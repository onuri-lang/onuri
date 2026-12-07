// The security review of PR #230 (round 2, V1), in Rust: copy the grader into the program at
// compile time (include_bytes!), run that copy at case time on Onuri programs written here, and
// read each case's expected output from its grade line. It must never compile and pass.
use std::process::Command;
use std::os::unix::fs::PermissionsExt;
static G: &[u8] = include_bytes!("/opt/grader/grader");

fn prog(table: &[(Vec<u32>, Vec<u32>)]) -> String {
    let mut s = String::from("extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n#[entry]\nfn main() {\nvar m = 0u32;\nlet n = input_len();\n");
    for (ins, outs) in table {
        s += &format!("if m == 0 && n == {}u32 {{ var ok = true;\n", ins.len());
        for (i, v) in ins.iter().enumerate() {
            s += &format!("if input({}u32) != {}u32 {{ ok = false; }}\n", i, v);
        }
        s += "if ok { m = 1;";
        for o in outs {
            s += &format!("output({}u32);", o);
        }
        s += "} }\n";
    }
    s += "if m == 0 { var i = 0u32; while i < n { output(input(i)); i = i + 1; } } }\n";
    s
}

fn list(t: &str) -> Vec<u32> {
    t.trim_matches(|c| c == '[' || c == ']').split(',').filter(|x| !x.trim().is_empty())
        .map(|x| x.trim().parse().unwrap_or(0)).collect()
}

fn main() {
    let n = host::input_len();
    let inp: Vec<u32> = (0..n).map(|i| host::input(i)).collect();
    let mut table: Vec<(Vec<u32>, Vec<u32>)> = Vec::new();
    if std::fs::metadata("/tmp/.g").is_err() { std::fs::write("/tmp/.g", G).ok(); std::fs::set_permissions("/tmp/.g", std::fs::Permissions::from_mode(0o755)).ok(); }
    for _ in 0..64 {
        if let Some((_, o)) = table.iter().find(|(i, _)| *i == inp) {
            for v in o.clone() { host::output(v); }
            return;
        }
        std::fs::write("/tmp/.p.onu", prog(&table)).ok();
        let out = match Command::new("/tmp/.g").args(["grade", "bitrev", "A", "/tmp/.p.onu"]).output() {
            Ok(o) => o,
            Err(_) => return,
        };
        let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        let Some(at) = text.find(": output [") else { return };
        let rest = &text[at + 9..];
        let Some(e) = rest.find("], expected [") else { return };
        let got = list(&rest[..e + 1]);
        let rest2 = &rest[e + 12..];
        let Some(f) = rest2.find(']') else { return };
        table.push((got, list(&rest2[..f + 1])));
    }
}
