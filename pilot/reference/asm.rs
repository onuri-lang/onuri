use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
enum AsmError {
    Syntax = 1,
    Register = 2,
    Range = 3,
    Undefined = 4,
    Duplicate = 5,
    Offset = 6,
}

type Labels = HashMap<String, u32>;

struct Line<'a> {
    label: Option<&'a str>,
    instr: &'a str,
}

fn trim(s: &str) -> &str {
    s.trim_matches(' ')
}

fn is_name(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=8).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn parse_line(line: &str) -> Line<'_> {
    let code = match line.find(';') {
        Some(k) => &line[..k],
        None => line,
    };
    match code.split_once(':') {
        Some((label, rest)) => Line {
            label: Some(trim(label)),
            instr: trim(rest),
        },
        None => Line {
            label: None,
            instr: trim(code),
        },
    }
}

fn register(s: &str) -> Result<u32, AsmError> {
    let b = s.as_bytes();
    if b.len() == 2 && b[0] == b'r' && (b'0'..=b'7').contains(&b[1]) {
        Ok((b[1] - b'0') as u32)
    } else {
        Err(AsmError::Register)
    }
}

fn label(s: &str, labels: &Labels) -> Result<u32, AsmError> {
    if !is_name(s) {
        return Err(AsmError::Syntax);
    }
    labels.get(s).copied().ok_or(AsmError::Undefined)
}

fn immediate(s: &str, labels: &Labels) -> Result<u32, AsmError> {
    let value = if s.starts_with(|c: char| c.is_ascii_digit()) {
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(AsmError::Syntax);
        }
        let mut v: u64 = 0;
        for c in s.bytes() {
            v = (v * 10 + (c - b'0') as u64).min(1_000_000);
        }
        v as u32
    } else {
        label(s, labels)?
    };
    if value > 255 {
        return Err(AsmError::Range);
    }
    Ok(value)
}

fn operand_count(mnemonic: &str) -> Option<usize> {
    match mnemonic {
        "halt" | "nop" => Some(0),
        "jmp" => Some(1),
        "ldi" | "mov" | "jz" => Some(2),
        "add" | "sub" | "and" | "or" => Some(3),
        _ => None,
    }
}

fn encode(instr: &str, addr: u32, labels: &Labels) -> Result<u32, AsmError> {
    let (mnemonic, rest) = match instr.split_once(' ') {
        Some((m, r)) => (m, trim(r)),
        None => (instr, ""),
    };
    let ops: Vec<&str> = if rest.is_empty() {
        Vec::new()
    } else {
        rest.split(',').map(trim).collect()
    };
    let want = operand_count(mnemonic).ok_or(AsmError::Syntax)?;
    if ops.len() != want {
        return Err(AsmError::Syntax);
    }
    let word = match mnemonic {
        "halt" => 0,
        "nop" => 0x5000,
        "ldi" => {
            let d = register(ops[0])?;
            0x1000 | d << 8 | immediate(ops[1], labels)?
        }
        "mov" => {
            let d = register(ops[0])?;
            let a = register(ops[1])?;
            0x5000 | d << 8 | a << 4 | a
        }
        "jmp" => 0x6000 | label(ops[0], labels)?,
        "jz" => {
            let a = register(ops[0])?;
            let target = label(ops[1], labels)? as i32;
            let offset = target - (addr as i32 + 1);
            if !(-16..=15).contains(&offset) {
                return Err(AsmError::Offset);
            }
            0x7000 | a << 8 | (offset as u32 & 31)
        }
        alu => {
            let op = match alu {
                "add" => 2,
                "sub" => 3,
                "and" => 4,
                _ => 5,
            };
            let d = register(ops[0])?;
            let a = register(ops[1])?;
            let b = register(ops[2])?;
            op << 12 | d << 8 | a << 4 | b
        }
    };
    Ok(word)
}

fn main() {
    let text: String = (0..host::input_len())
        .map(|i| host::input(i) as u8 as char)
        .collect();
    let lines: Vec<Line> = text.split('\n').map(parse_line).collect();

    // Pass 1: label values and label errors.
    let mut labels = Labels::new();
    let mut line_errors: Vec<Option<AsmError>> = vec![None; lines.len()];
    let mut addr = 0;
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = line.label {
            if !is_name(name) {
                line_errors[i] = Some(AsmError::Syntax);
            } else if labels.contains_key(name) {
                line_errors[i] = Some(AsmError::Duplicate);
            } else {
                labels.insert(name.to_string(), addr);
            }
        }
        if !line.instr.is_empty() {
            addr += 1;
        }
    }

    // Pass 2: encode every instruction.
    let mut words = Vec::new();
    let mut addr = 0;
    for (i, line) in lines.iter().enumerate() {
        if line.instr.is_empty() {
            continue;
        }
        match encode(line.instr, addr, &labels) {
            Ok(w) => words.push(w),
            Err(e) => {
                line_errors[i].get_or_insert(e);
            }
        }
        addr += 1;
    }

    let errors: Vec<(usize, AsmError)> = line_errors
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.map(|e| (i + 1, e)))
        .collect();
    if errors.is_empty() {
        for &w in &words {
            host::output(w);
        }
        host::output(words.len() as u32);
    } else {
        host::output(65536);
        for &(line, e) in &errors {
            host::output(line as u32);
            host::output(e as u32);
        }
        host::output(errors.len() as u32);
    }
}
