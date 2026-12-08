//! Stage-1 task `asm`: a two-pass assembler (labels with forward references, operand checks,
//! bit fields, a signed 5-bit branch offset) that reports the first error of every line.

use crate::bench::{Task, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "asm",
    text: include_str!("../../../pilot/tasks/asm.md"),
    cases,
    expected: asm,
    trace: None,
    no_heap: false,
    contract: None,
};

/// Whether a case is within the limits the task text states.
pub fn within(c: &[u32]) -> bool {
    let labels = c.iter().filter(|&&b| b == b':' as u32).count();
    c.len() <= 250 && c.iter().all(|&b| b < 128) && labels <= 16
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // The branch offset counted from the branch itself, not from the next instruction.
    (
        "let off = (l as i32) - ((addr + 1) as i32);",
        "let off = (l as i32) - (addr as i32);",
    ),
    // r8 and r9 accepted.
    (
        "src[b + 1] >= 48 && src[b + 1] <= 55 {",
        "src[b + 1] >= 48 && src[b + 1] <= 57 {",
    ),
    // Names of 9 characters accepted.
    (
        "if e - b > 8 { return false; }",
        "if e - b > 9 { return false; }",
    ),
    // A second definition of a label is not an error.
    (
        "} else if lookup(&labs, &src, p.lb, p.le) < 16 {",
        "} else if false {",
    ),
    // A line whose label is bad takes no address.
    (
        "if has_instr { addr += 1; }",
        "if has_instr && err[line] == 0 { addr += 1; }",
    ),
    // Comments not removed before looking for a label.
    ("let end = find_byte(src, b, e, 59);", "let end = e;"),
];

fn b(s: &str) -> Vec<u32> {
    s.bytes().map(u32::from).collect()
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "asm",
        hidden,
        [
            b("ldi r2, 1\nl: sub r1, r1, r2\njz r1, e\njmp l\ne: halt"),
            b("x: add r1, r8, r2\nx: halt\njmp y ; z"),
        ],
        || {
            [
                "",
                "halt",
                "a:\n; only a comment\n\nb: ldi r0, b ; b is 0\n  c :\nldi r7, c\nmov r3, r4\nnop\nd:",
                "HALT\nhalt r1\nadd r1,r2\nldi r1, 256\nldi r1, 255\nldi r1, 0x1\nldi r1, -1\njmp 5\nldi r1,\nldi r10, 1",
                "1a: halt\nabcdefghi: halt\nabcdefgh: halt\n : halt\nldi R1, 1\nadd r1, r2, r3, r4\nand r0,r7,r1\nor  r1 , r2 ,r3",
                &["s: jz r0, e\njz r3, f\n", &"nop\n".repeat(14), "e: halt\nnop\nf: halt\njz r1, s"].concat(),
                &["s: nop\n", &"nop\n".repeat(14), "jz r0, s\njz r5, s\njz r1, t\nt: halt"].concat(),
                // A line with an error still takes an address.
                &["1x: nop\ns: nop\n", &"nop\n".repeat(14), "jz r0, s"].concat(),
                "a: b: halt\na: ldi r9, q\nx: jz r1, x\nx:y: halt\nhalt,\nldi r1 7\njmp a ;\njmp  b\njz r1 , a , b",
                "z9: ldi r1, 007\nz9x: ldi r1, z9x\nldi r2, 99999999999\nsub r1, r1 r1\nx\t: halt\nmov r1\nmov r1, r1, r1\njmp z9x:",
            ]
            .iter()
            .map(|s| b(s))
            .collect()
        },
        seeded,
    )
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let clean = rng.next(2) == 0;
    let names = ["a", "b", "loop", "end", "x1", "next"];
    let mut defined = Vec::new();
    let mut out = String::new();
    let mut labels = 0;
    loop {
        let mut line = String::new();
        if rng.next(4) == 0 && labels < 6 {
            let n = names[rng.next(6) as usize];
            if !(clean && defined.contains(&n)) {
                defined.push(n);
                labels += 1;
                line.push_str(n);
                line.push_str([": ", ":", " : "][rng.next(3) as usize]);
            }
        }
        let reg = |rng: &mut Lcg| format!("r{}", rng.next(if clean { 8 } else { 10 }));
        let label = |rng: &mut Lcg| names[rng.next(if clean { 2 } else { 6 }) as usize].to_string();
        let instr = match rng.next(9) {
            0 => "halt".to_string(),
            1 => "nop".to_string(),
            2 => {
                let r = reg(rng);
                let imm = if rng.next(3) == 0 {
                    label(rng)
                } else {
                    rng.next(if clean { 256 } else { 300 }).to_string()
                };
                format!("ldi {r}, {imm}")
            }
            3 | 4 => {
                let op = ["add", "sub", "and", "or"][rng.next(4) as usize];
                let (d, a, c) = (reg(rng), reg(rng), reg(rng));
                format!("{op} {d}, {a},{c}")
            }
            5 => {
                let (d, a) = (reg(rng), reg(rng));
                format!("mov {d}, {a}")
            }
            6 => format!("jmp {}", label(rng)),
            7 => {
                let r = reg(rng);
                format!("jz {r}, {}", label(rng))
            }
            _ => String::new(),
        };
        line.push_str(&instr);
        if rng.next(5) == 0 {
            line.push_str(" ; note");
        }
        if !clean && rng.next(5) == 0 && !line.is_empty() {
            let at = rng.next(line.len() as u32) as usize;
            let c = [',', ':', ' ', 'Q', '9', 'r'][rng.next(6) as usize];
            line.insert(at, c);
        }
        if out.len() + line.len() + 1 > 230 {
            break;
        }
        out.push_str(&line);
        out.push('\n');
        if rng.next(16) == 0 {
            break;
        }
    }
    if clean {
        // Define the labels the clean program may use, at the end.
        for n in ["a", "b"] {
            if !defined.contains(&n) {
                out.push_str(n);
                out.push_str(":\n");
            }
        }
    }
    b(&out)
}

// The reference.

fn valid_name(s: &[u8]) -> bool {
    (1..=8).contains(&s.len())
        && s[0].is_ascii_lowercase()
        && s.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn trim(s: &[u8]) -> &[u8] {
    let a = s.iter().position(|&c| c != b' ').unwrap_or(s.len());
    let e = s.iter().rposition(|&c| c != b' ').map_or(a, |e| e + 1);
    &s[a..e]
}

/// A line without its comment, split into the label part (if any) and the instruction part.
fn split(line: &[u8]) -> (Option<&[u8]>, &[u8]) {
    let line = &line[..line.iter().position(|&c| c == b';').unwrap_or(line.len())];
    match line.iter().position(|&c| c == b':') {
        Some(k) => (Some(trim(&line[..k])), trim(&line[k + 1..])),
        None => (None, trim(line)),
    }
}

fn reg(s: &[u8]) -> Result<u32, u32> {
    match s {
        [b'r', d @ b'0'..=b'7'] => Ok((d - b'0') as u32),
        _ => Err(2),
    }
}

fn label(s: &[u8], labels: &[(&[u8], u32)]) -> Result<u32, u32> {
    if !valid_name(s) {
        return Err(1);
    }
    labels.iter().find(|l| l.0 == s).map(|l| l.1).ok_or(4)
}

fn imm(s: &[u8], labels: &[(&[u8], u32)]) -> Result<u32, u32> {
    let v = if s.first().is_some_and(u8::is_ascii_digit) {
        if !s.iter().all(u8::is_ascii_digit) {
            return Err(1);
        }
        s.iter()
            .fold(0u64, |v, &c| (v * 10 + (c - b'0') as u64).min(1 << 20)) as u32
    } else {
        label(s, labels)?
    };
    if v > 255 { Err(3) } else { Ok(v) }
}

fn encode(instr: &[u8], addr: u32, labels: &[(&[u8], u32)]) -> Result<u32, u32> {
    let (mn, rest) = match instr.iter().position(|&c| c == b' ') {
        Some(k) => (&instr[..k], trim(&instr[k + 1..])),
        None => (instr, &b""[..]),
    };
    let ops: Vec<&[u8]> = if rest.is_empty() {
        Vec::new()
    } else {
        rest.split(|&c| c == b',').map(trim).collect()
    };
    let want = match mn {
        b"halt" | b"nop" => 0,
        b"jmp" => 1,
        b"ldi" | b"mov" | b"jz" => 2,
        b"add" | b"sub" | b"and" | b"or" => 3,
        _ => return Err(1),
    };
    if ops.len() != want {
        return Err(1);
    }
    Ok(match mn {
        b"halt" => 0,
        b"nop" => 0x5000,
        b"ldi" => {
            let d = reg(ops[0])?;
            0x1000 | d << 8 | imm(ops[1], labels)?
        }
        b"mov" => {
            let d = reg(ops[0])?;
            let a = reg(ops[1])?;
            0x5000 | d << 8 | a << 4 | a
        }
        b"jmp" => 0x6000 | label(ops[0], labels)?,
        b"jz" => {
            let a = reg(ops[0])?;
            let off = label(ops[1], labels)? as i32 - (addr as i32 + 1);
            if !(-16..=15).contains(&off) {
                return Err(6);
            }
            0x7000 | a << 8 | (off as u32 & 31)
        }
        _ => {
            let op = [&b"add"[..], b"sub", b"and", b"or"]
                .iter()
                .position(|&m| m == mn)
                .unwrap();
            let d = reg(ops[0])?;
            let a = reg(ops[1])?;
            let c = reg(ops[2])?;
            (2 + op as u32) << 12 | d << 8 | a << 4 | c
        }
    })
}

fn asm(input: &[u32]) -> Vec<u32> {
    let src: Vec<u8> = input.iter().map(|&c| c as u8).collect();
    let lines: Vec<&[u8]> = src.split(|&c| c == b'\n').collect();
    // Pass 1: label addresses, and label errors.
    let mut labels: Vec<(&[u8], u32)> = Vec::new();
    let mut label_err = vec![0; lines.len()];
    let mut addr = 0;
    for (i, line) in lines.iter().enumerate() {
        let (lab, instr) = split(line);
        if let Some(l) = lab {
            if !valid_name(l) {
                label_err[i] = 1;
            } else if labels.iter().any(|x| x.0 == l) {
                label_err[i] = 5;
            } else {
                labels.push((l, addr));
            }
        }
        if !instr.is_empty() {
            addr += 1;
        }
    }
    // Pass 2: encoding.
    let (mut words, mut errors, mut addr) = (Vec::new(), Vec::new(), 0);
    for (i, line) in lines.iter().enumerate() {
        let (_, instr) = split(line);
        let mut err = label_err[i];
        if !instr.is_empty() {
            match encode(instr, addr, &labels) {
                Ok(w) => words.push(w),
                Err(e) if err == 0 => err = e,
                Err(_) => {}
            }
            addr += 1;
        }
        if err != 0 {
            errors.extend([i as u32 + 1, err]);
        }
    }
    if errors.is_empty() {
        let n = words.len() as u32;
        words.push(n);
        words
    } else {
        let n = errors.len() as u32 / 2;
        [vec![65536], errors, vec![n]].concat()
    }
}
