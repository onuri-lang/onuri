//! The input: the chip's geometry and the script of commands.

use crate::host;

/// The chip and its limits, from the first four input words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// `P`: the number of pages.
    pub pages: usize,
    /// `S`: the number of slots of each page.
    pub slots: usize,
    /// `W`: the largest allowed wear gap.
    pub max_gap: u32,
    /// `M`: the most chip actions one command may use.
    pub budget: usize,
}

/// One command of the script. A PUT's value is not kept: every result is an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Put { key: u32 },
    Del { key: u32 },
    Get { key: u32 },
    Snap,
    Free { snap: u32 },
    Read { snap: u32, key: u32 },
}

/// The whole input, split into its parts.
#[derive(Debug, Clone)]
pub struct Script {
    pub geometry: Geometry,
    pub commands: Vec<Command>,
}

/// All the input words.
pub fn read_input() -> Vec<u32> {
    (0..host::input_len()).map(host::input).collect()
}

/// Splits the input words into the geometry and the commands. The input is well formed; a
/// command cut short or an unknown opcode ends the script.
pub fn parse(words: &[u32]) -> Script {
    let word = |i: usize| words.get(i).copied().unwrap_or(0);
    let geometry = Geometry {
        pages: word(0) as usize,
        slots: word(1) as usize,
        max_gap: word(2),
        budget: word(3) as usize,
    };
    let mut commands = Vec::new();
    let mut at = 4;
    while at < words.len() {
        let arity = match words[at] {
            1 | 6 => 2,
            2 | 3 | 5 => 1,
            4 => 0,
            _ => break,
        };
        let operands = match words.get(at + 1..at + 1 + arity) {
            Some(operands) => operands,
            None => break,
        };
        let command = match (words[at], operands) {
            (1, &[key, _value]) => Command::Put { key },
            (2, &[key]) => Command::Del { key },
            (3, &[key]) => Command::Get { key },
            (4, &[]) => Command::Snap,
            (5, &[snap]) => Command::Free { snap },
            (6, &[snap, key]) => Command::Read { snap, key },
            _ => break,
        };
        commands.push(command);
        at += 1 + arity;
    }
    Script { geometry, commands }
}
