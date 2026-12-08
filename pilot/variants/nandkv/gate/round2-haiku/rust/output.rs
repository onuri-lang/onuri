//! Collecting the output words (output.py).

pub struct Output {
    pub words: Vec<u64>,
}

impl Output {
    pub fn new() -> Output {
        Output { words: Vec::new() }
    }

    pub fn add(&mut self, actions: &Vec<Vec<u64>>, result: Option<u64>) {
        self.words.push(actions.len() as u64);
        for action in actions {
            self.words.extend(action.iter().copied());
        }
        if let Some(r) = result {
            self.words.push(r);
        }
    }
}
