//! stepmeter DIR CASES.txt [K]: compile the package DIR (candidate A, as the grader does), run it on
//! every case (one line of space-separated u32 words each) on interp::Machine with host::TaskHost
//! and step_limit = Some(u64::MAX) (metered, no budget: the counting of pilot::onuri_steps_per_case).
//! Prints per case: index, steps, wall ms, output words. K threads (each takes cases i % K == t).
use onuri_interp::front::Candidate;
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, with_stack};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let pkg = onuri_interp::front::modules::compile_dir(std::path::Path::new(&a[1]), Candidate::A);
    let m = match pkg {
        Ok(p) => p.module,
        Err(d) => {
            println!("COMPILE {}", d.to_json());
            std::process::exit(1)
        }
    };
    let cases: Vec<Vec<u32>> = std::fs::read_to_string(&a[2])
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().map(|x| x.parse().unwrap()).collect())
        .collect();
    let k: usize = a.get(3).map_or(1, |x| x.parse().unwrap());
    let m = std::sync::Arc::new(m);
    let cases = std::sync::Arc::new(cases);
    let mut hs = Vec::new();
    for t in 0..k {
        let m = m.clone();
        let cases = cases.clone();
        hs.push(std::thread::spawn(move || {
            let mut res = Vec::new();
            for (i, inp) in cases.iter().enumerate() {
                if i % k != t {
                    continue;
                }
                let m2 = m.clone();
                let inp2 = inp.clone();
                let r = with_stack(move || {
                    let mut vm = Machine::new(&m2, TaskHost::new(inp2)).map_err(|d| d.to_json())?;
                    vm.step_limit = Some(u64::MAX);
                    let t0 = std::time::Instant::now();
                    let r = vm.run_entry();
                    let ms = t0.elapsed().as_millis();
                    let steps = vm.steps();
                    match r {
                        Ok(_) => Ok((steps, ms, vm.host.output.clone())),
                        Err(d) => Err(format!("RUNERR steps {steps} {}", d.to_json())),
                    }
                });
                let line = match r {
                    Ok((s, ms, o)) => format!(
                        "{i} {s} {ms} {}",
                        o.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ")
                    ),
                    Err(e) => format!("{i} ERR {e}"),
                };
                println!("{line}");
                res.push(line);
            }
            res
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
}
