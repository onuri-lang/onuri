// nandkv, the Opus re-gate program (round 3) ported to Rust from main.py: a depth-first search
// with restarts, a growing node limit and random jitter after the first attempt.
//
// Python's time.process_time() (CPU seconds) is std::time::Instant (wall seconds) here, with the
// same 80 s / 79 s limits. sys.setrecursionlimit(14000) has no counterpart: the search depth is
// bounded by the word budget (at most 256 words).
mod chip;
mod model;
mod planner;
mod reader;
mod writer;

fn main() {
    let words = reader::read_input();
    let (p, s, w, m, cmds) = reader::parse(&words);
    let md = model::build_phases(&cmds);
    let mut ch = chip::Chip::new(p, s, w, md.rkey, md.rkind);
    ch.set_life(md.live_until);
    let mut pl = planner::Planner::new(ch, m, cmds, md.pre, md.post, md.info);
    pl.setup_budget(words.len() as i64);
    let pages: chip::Pages = (0..p).map(|_| Vec::new()).collect();
    let counts: chip::Counts = (0..p).map(|_| 0).collect();
    let mut ok = false;
    let mut limit: i64 = 20000;
    let mut attempt: i64 = 0;
    let start = pl.clock();
    pl.deadline = start + 80.0;
    loop {
        pl.nodes = 0;
        pl.node_limit = limit;
        pl.acts = Vec::new();
        pl.words = 0;
        match pl.solve(0, 0, &pages, &counts) {
            Ok(b) => {
                ok = b;
                break;
            }
            Err(planner::Abort) => {}
        }
        if pl.clock() - start > 79.0 {
            break;
        }
        attempt += 1;
        pl.rng = Some(planner::Rng::new(attempt));
        limit = (limit as f64 * 1.3) as i64;
    }
    let mut out: Vec<Vec<Option<i64>>> = Vec::new();
    for x in pl.out.iter() {
        match x {
            Some(v) => out.push(v.clone()),
            None => {
                if ok {
                    panic!("None in out"); // Python would fail iterating None
                }
                out.push(vec![Some(0)]);
            }
        }
    }
    writer::emit(&out);
}
