// nandkv, round-2 Opus program: a beam search over the whole command script, retried with
// wider beams and other score weights until a plan replays cleanly. The 40 s deadline uses
// std::time::Instant (Python: time.time()).

mod chip;
mod planner;
mod reader;
mod store;
mod writer;

use std::time::{Duration, Instant};

use chip::Chip;
use planner::Planner;
use store::build_timeline;
use writer::{emit, render, NONE};

const WEIGHTS: [(f64, f64, f64); 8] = [
    (2.0, 0.0, 1.0),
    (1.0, 0.0, 0.0),
    (1.5, 0.5, 1.0),
    (3.0, 0.0, 2.0),
    (1.5, 0.0, 0.5),
    (1.0, 0.5, 0.0),
    (2.5, 0.0, 0.0),
    (1.2, 0.0, 2.0),
];
const BEAMS: [usize; 5] = [8, 25, 70, 200, 600];

fn main() {
    let start = Instant::now();
    let words = reader::read_words();
    let (p, s, w, m, cmds) = reader::parse(&words);
    let (steps, rec_key, rec_val) = build_timeline(&cmds);
    let chip = Chip::new(p, s, w, rec_key, rec_val);
    let deadline = start + Duration::from_secs_f64(40.0);
    let mut schedule = Vec::new();
    for b in BEAMS {
        for (wf, wd, wb) in WEIGHTS {
            schedule.push((b, wf, wd, wb));
        }
    }
    let mut result: Option<Vec<u32>> = None;
    for (beam, wf, wd, wb) in schedule {
        if Instant::now() > deadline {
            break;
        }
        let Some(seq) = Planner::new(&chip, &steps, m, beam, wf, wd, deadline, wb).run() else {
            continue;
        };
        result = render(&chip, &steps, m, &seq);
        if result.is_some() {
            break;
        }
    }
    let result = match result {
        Some(r) => r,
        None => {
            let mut r = Vec::new();
            for st in &steps {
                r.push(0);
                if st.has_result {
                    r.push(NONE);
                }
            }
            r
        }
    };
    emit(&result);
}
