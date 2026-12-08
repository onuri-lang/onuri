//! Turning a plan into output words, checking every rule on the way.

use std::rc::Rc;

use crate::chip::{find_slot, Chip};
use crate::host;
use crate::planner::{Act, Node};
use crate::store::Step;

pub const NONE: u32 = 4294967295;

/// Replay the plan from an empty chip; return the output words or None if any rule breaks.
pub fn render(chip: &Chip, steps: &[Step], m: u32, seq: &[Rc<Node>]) -> Option<Vec<u32>> {
    let (p, s, w) = (chip.p, chip.s, chip.w);
    let mut pages: Vec<Vec<u32>> = vec![Vec::new(); p];
    let mut cnt: Vec<i64> = vec![0; p];
    let mut out: Vec<u32> = Vec::new();
    for (st, node) in steps.iter().zip(seq.iter()) {
        let acts = &node.acts;
        if acts.len() as i64 > m as i64 {
            return None;
        }
        out.push(acts.len() as u32);
        for a in acts {
            match *a {
                Act::Move(src, dst) => {
                    let (sp, sj) = (src / s, src % s);
                    let (dp, dj) = (dst / s, dst % s);
                    if sj >= pages[sp].len() || dj != pages[dp].len() || dj >= s {
                        return None;
                    }
                    let n = pages[sp][sj];
                    pages[dp].push(n);
                    out.extend([1, src as u32, dst as u32]);
                }
                Act::Erase(v) => {
                    pages[v] = Vec::new();
                    cnt[v] += 1;
                    if cnt.iter().max().unwrap() - cnt.iter().min().unwrap() > w {
                        return None;
                    }
                    out.extend([2, v as u32]);
                }
            }
            if !chip.valid(&pages, &st.need_pre, &st.del_pre) {
                return None;
            }
        }
        if st.writes {
            let Some(t) = node.target else {
                return None;
            };
            if pages[t].len() >= s {
                return None;
            }
            let addr = t * s + pages[t].len();
            pages[t].push(st.num);
            out.push(addr as u32);
        } else if st.op == 2 {
            out.push(NONE);
        } else if st.op == 3 || st.op == 6 {
            match st.query {
                None => out.push(NONE),
                Some(q) => {
                    let addr = find_slot(&pages, s, q)?;
                    out.push(addr as u32);
                }
            }
        }
        if !chip.valid(&pages, &st.need_post, &st.del_post) {
            return None;
        }
    }
    if out.len() > 256 {
        return None;
    }
    Some(out)
}

pub fn emit(words: &[u32]) {
    for &w in words {
        host::output(w);
    }
}
