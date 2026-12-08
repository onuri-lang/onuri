// reader.py: the input words, and the commands they spell.
use crate::host;

pub fn read_input() -> Vec<i64> {
    let n = host::input_len();
    let mut words = Vec::new();
    for i in 0..n {
        words.push(host::input(i) as i64);
    }
    words
}

// A command tuple: (1, k, v), (op, k) for 2 and 3, (4,), (5, s), (6, s, k).
pub type Cmd = Vec<i64>;

// Returns (P, S, W, M, cmds). A missing word panics, as Python's IndexError.
pub fn parse(words: &Vec<i64>) -> (i64, i64, i64, i64, Vec<Cmd>) {
    let (p, s, w, m) = (words[0], words[1], words[2], words[3]);
    let mut cmds: Vec<Cmd> = Vec::new();
    let mut i = 4usize;
    let n = words.len();
    while i < n {
        let op = words[i];
        if op == 1 {
            cmds.push(vec![1, words[i + 1], words[i + 2]]);
            i += 3;
        } else if op == 2 || op == 3 {
            cmds.push(vec![op, words[i + 1]]);
            i += 2;
        } else if op == 4 {
            cmds.push(vec![4]);
            i += 1;
        } else if op == 5 {
            cmds.push(vec![5, words[i + 1]]);
            i += 2;
        } else if op == 6 {
            cmds.push(vec![6, words[i + 1], words[i + 2]]);
            i += 3;
        } else {
            break;
        }
    }
    (p, s, w, m, cmds)
}
