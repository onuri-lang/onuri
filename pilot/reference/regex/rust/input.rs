//! Splits the input words into the pattern, the step budget and the subjects.

pub struct Input {
    pub pattern: Vec<u8>,
    pub budget: u32,
    pub subjects: Vec<Vec<u8>>,
}

/// Reads the words in order; the text promises a well-formed input.
struct Words {
    pos: u32,
}

impl Words {
    fn next(&mut self) -> u32 {
        let w = crate::host::input(self.pos);
        self.pos += 1;
        w
    }

    fn bytes(&mut self, n: u32) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

impl Input {
    pub fn read() -> Input {
        let mut w = Words { pos: 0 };
        let plen = w.next();
        let pattern = w.bytes(plen);
        let budget = w.next();
        let count = w.next();
        let mut subjects = Vec::new();
        for _ in 0..count {
            let len = w.next();
            subjects.push(w.bytes(len));
        }
        Input {
            pattern,
            budget,
            subjects,
        }
    }
}
