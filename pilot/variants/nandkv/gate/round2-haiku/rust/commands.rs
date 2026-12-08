//! Reading the command script from the input words (commands.py).

/// A list of (number, opcode, operands); numbers count from 1.
pub fn parse_commands(words: &[u64]) -> Vec<(u64, u64, Vec<u64>)> {
    let mut commands = Vec::new();
    let mut i = 0usize;
    let mut num = 0u64;
    while i < words.len() {
        let op = words[i];
        num += 1;
        let args: Vec<u64>;
        let size: usize;
        if op == 1 || op == 6 {
            args = vec![words[i + 1], words[i + 2]];
            size = 3;
        } else if op == 2 || op == 3 || op == 5 {
            args = vec![words[i + 1]];
            size = 2;
        } else if op == 4 {
            args = vec![];
            size = 1;
        } else {
            panic!("unknown opcode {}", op);
        }
        commands.push((num, op, args));
        i += size;
    }
    commands
}
