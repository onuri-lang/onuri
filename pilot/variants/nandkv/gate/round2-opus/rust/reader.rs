use crate::host;

pub struct Cmd {
    pub op: u32,
    pub args: Vec<u32>,
}

pub fn read_words() -> Vec<u32> {
    let n = host::input_len();
    (0..n).map(host::input).collect()
}

/// Return (P, S, W, M, commands); a command is (opcode, operands).
pub fn parse(words: &[u32]) -> (u32, u32, u32, u32, Vec<Cmd>) {
    let (p, s, w, m) = (words[0], words[1], words[2], words[3]);
    let mut cmds = Vec::new();
    let mut i = 4;
    let n = words.len();
    while i < n {
        let op = words[i];
        let k = match op {
            1 => 2,
            2 => 1,
            3 => 1,
            4 => 0,
            5 => 1,
            6 => 2,
            _ => panic!("KeyError: unknown opcode {op}"),
        };
        // Python's slice words[i + 1:i + 1 + k] stops at the end of the list.
        let end = (i + 1 + k).min(n);
        cmds.push(Cmd { op, args: words[i + 1..end].to_vec() });
        i += 1 + k;
    }
    (p, s, w, m, cmds)
}
