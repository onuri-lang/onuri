use crate::host;
use crate::planner::Action;

/// Collects output words and sends them with host::output at the end.
pub struct Writer {
    pub words: Vec<u32>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer { words: Vec::new() }
    }

    pub fn emit(&mut self, actions: &[Action], result: Option<u32>) {
        let w = &mut self.words;
        w.push(actions.len() as u32);
        for act in actions {
            match *act {
                Action::M(a, b) => w.extend([1, a, b]),
                Action::E(p) => w.extend([2, p]),
            }
        }
        if let Some(r) = result {
            w.push(r);
        }
    }

    pub fn flush(&self) {
        for &v in &self.words {
            host::output(v);
        }
    }
}
