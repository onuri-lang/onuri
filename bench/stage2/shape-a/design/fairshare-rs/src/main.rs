//! Shape-A design prototype for `fairshare`: the same three forms as `../fairshare.py`
//! (`ref`, `half`, `naive`), single-threaded. Words on stdin; completion (hi, lo) per flow out.
use std::collections::VecDeque;
use std::io::Read;

const INF: u64 = 1 << 62;

struct Flow {
    a: u64,
    w: u64,
    s: u64,
}

fn solve_ref(fl: &[Flow], drain: bool) -> Vec<u64> {
    let n = fl.len();
    let mut rem: Vec<u64> = fl.iter().map(|f| f.s).collect();
    let w: Vec<u64> = fl.iter().map(|f| f.w).collect();
    let mut done = vec![0u64; n];
    let mut q: VecDeque<usize> = VecDeque::new();
    let mut cur: Option<(usize, u64)> = None;
    let mut now = 0u64;
    let advance = |t: u64,
                       q: &mut VecDeque<usize>,
                       cur: &mut Option<(usize, u64)>,
                       now: &mut u64,
                       rem: &mut Vec<u64>,
                       done: &mut Vec<u64>| {
        while *now < t {
            if let Some((f, bud)) = *cur {
                let s = bud.min(rem[f]).min(t - *now);
                rem[f] -= s;
                *now += s;
                *cur = None;
                if rem[f] == 0 {
                    done[f] = *now;
                } else if bud == s {
                    q.push_back(f);
                } else {
                    *cur = Some((f, bud - s));
                }
                continue;
            }
            if q.is_empty() {
                *now = t;
                return;
            }
            // `drain`: the middle form of the onuri#246 review: turn by turn until the last
            // arrival, whole passes only in the final run-on (t == INF).
            let mut k = 0u64;
            let mut tw = 0u64;
            if !drain || t == INF {
                k = INF;
                for &f in q.iter() {
                    tw += w[f];
                    k = k.min((rem[f] - 1) / w[f]);
                }
                k = k.min((t - *now) / tw);
            }
            if k > 0 {
                for &f in q.iter() {
                    rem[f] -= k * w[f];
                }
                *now += k * tw;
            }
            for _ in 0..q.len() {
                if *now >= t {
                    break;
                }
                let Some(f) = q.pop_front() else { break };
                let s = w[f].min(rem[f]).min(t - *now);
                rem[f] -= s;
                *now += s;
                if rem[f] == 0 {
                    done[f] = *now;
                } else if s == w[f] {
                    q.push_back(f);
                } else {
                    *cur = Some((f, w[f] - s));
                    break;
                }
            }
        }
    };
    let mut i = 0;
    while i < n {
        let t = fl[i].a;
        advance(t, &mut q, &mut cur, &mut now, &mut rem, &mut done);
        while i < n && fl[i].a == t {
            q.push_back(i);
            i += 1;
        }
    }
    advance(INF, &mut q, &mut cur, &mut now, &mut rem, &mut done);
    done
}

fn solve_half(fl: &[Flow]) -> Vec<u64> {
    let n = fl.len();
    let mut rem: Vec<u64> = fl.iter().map(|f| f.s).collect();
    let mut done = vec![0u64; n];
    let mut q: VecDeque<usize> = VecDeque::new();
    let (mut cur, mut bud, mut now, mut i) = (usize::MAX, 0u64, 0u64, 0usize);
    loop {
        while i < n && fl[i].a <= now {
            q.push_back(i);
            i += 1;
        }
        let nxt = if i < n { fl[i].a } else { INF };
        if cur == usize::MAX {
            match q.pop_front() {
                Some(f) => {
                    cur = f;
                    bud = fl[f].w;
                }
                None => {
                    if i >= n {
                        return done;
                    }
                    now = nxt;
                    continue;
                }
            }
        }
        let s = bud.min(rem[cur]).min(nxt - now);
        rem[cur] -= s;
        bud -= s;
        now += s;
        if rem[cur] == 0 {
            done[cur] = now;
            cur = usize::MAX;
        } else if bud == 0 {
            q.push_back(cur);
            cur = usize::MAX;
        }
    }
}

fn solve_naive(fl: &[Flow]) -> Vec<u64> {
    let n = fl.len();
    let mut rem: Vec<u64> = fl.iter().map(|f| f.s).collect();
    let mut done = vec![0u64; n];
    let mut q: VecDeque<usize> = VecDeque::new();
    let (mut cur, mut bud, mut t, mut i, mut left) = (usize::MAX, 0u64, 0u64, 0usize, n);
    while left > 0 {
        while i < n && fl[i].a == t {
            q.push_back(i);
            i += 1;
        }
        if cur == usize::MAX {
            if let Some(f) = q.pop_front() {
                cur = f;
                bud = fl[f].w;
            }
        }
        if cur != usize::MAX {
            rem[cur] -= 1;
            bud -= 1;
            if rem[cur] == 0 {
                done[cur] = t + 1;
                cur = usize::MAX;
                left -= 1;
            } else if bud == 0 {
                q.push_back(cur);
                cur = usize::MAX;
            }
        }
        t += 1;
    }
    done
}

fn main() {
    let mode = std::env::args().nth(1).expect("ref|drain|half|naive");
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap();
    let w: Vec<u64> = s.split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert!(w.len() <= 256);
    let n = w[0] as usize;
    let fl: Vec<Flow> = (0..n)
        .map(|i| Flow { a: w[1 + 4 * i], w: w[2 + 4 * i], s: (w[3 + 4 * i] << 32) | w[4 + 4 * i] })
        .collect();
    let done = match mode.as_str() {
        "ref" => solve_ref(&fl, false),
        "drain" => solve_ref(&fl, true),
        "half" => solve_half(&fl),
        "naive" => solve_naive(&fl),
        _ => panic!("mode"),
    };
    let out: Vec<String> =
        done.iter().flat_map(|d| [(d >> 32).to_string(), (d & 0xFFFF_FFFF).to_string()]).collect();
    println!("{}", out.join(" "));
}
