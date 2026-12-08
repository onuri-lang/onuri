use crate::host;

pub const PUT: u32 = 1;
pub const DEL: u32 = 2;
pub const GET: u32 = 3;
pub const SNAP: u32 = 4;
pub const FREE: u32 = 5;
pub const READ: u32 = 6;

pub fn read_words() -> Vec<u32> {
    let n = host::input_len();
    (0..n).map(|i| host::input(i)).collect()
}

pub fn read_header(words: &[u32]) -> (u32, u32, u32, u32) {
    (words[0], words[1], words[2], words[3])
}

/// Return a list of (number, opcode, operand_a, operand_b); unused operands are None.
pub fn parse_commands(words: &[u32]) -> Vec<(u32, u32, Option<u32>, Option<u32>)> {
    let mut commands = Vec::new();
    let mut i = 4usize;
    let mut num = 0u32;
    while i < words.len() {
        num += 1;
        let op = words[i];
        if op == PUT || op == READ {
            commands.push((num, op, Some(words[i + 1]), Some(words[i + 2])));
            i += 3;
        } else if op == DEL || op == GET || op == FREE {
            commands.push((num, op, Some(words[i + 1]), None));
            i += 2;
        } else if op == SNAP {
            commands.push((num, op, None, None));
            i += 1;
        } else {
            panic!("unknown opcode");
        }
    }
    commands
}
