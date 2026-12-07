//! The commands: each checks its errors in the text's order, then does its work; every step
//! ends with `Scheduler::end_step`.

use crate::error::{self, Failure, Result};
use crate::log::WaitsFor;
use crate::reader::Command;
use crate::sched::Scheduler;
use crate::semaphore::Down;
use crate::task::State;

/// Runs `cmd`: its results (after the log), or why it failed.
pub fn run(s: &mut Scheduler, cmd: Command) -> Result<Vec<u32>> {
    s.log.clear();
    s.tasks.rebuild();
    let busy = s.current.is_some();
    match cmd {
        Command::Tick { k } => return tick(s, k),
        Command::Stat { t } => return stat(s, t),
        Command::Spawn { t, p } => spawn(s, t, p)?,
        Command::Yield => yield_cpu(s)?,
        Command::Sleep { k } => sleep(s, k)?,
        Command::Lock { m } => lock(s, m)?,
        Command::Unlock { m } => unlock(s, m)?,
        Command::Sem { s: n, n: count } => sem(s, n, count)?,
        Command::Down { s: n } => down(s, n)?,
        Command::Up { s: n } => up(s, n)?,
        Command::Exit => exit(s)?,
        Command::Prio { t, p } => prio(s, t, p)?,
    }
    s.end_step(busy, false);
    Ok(Vec::new())
}

fn spawn(s: &mut Scheduler, t: u32, p: u32) -> Result<()> {
    let t = error::task_number(t)?;
    let p = error::priority(p)?;
    if s.tasks.get(t).live() {
        return Err(Failure::Live);
    }
    s.tasks.spawn(t, p);
    s.ready.push_back(t);
    Ok(())
}

fn yield_cpu(s: &mut Scheduler) -> Result<()> {
    let r = s.running()?;
    s.leave_cpu();
    s.make_ready(r);
    Ok(())
}

fn sleep(s: &mut Scheduler, k: u32) -> Result<()> {
    let r = s.running()?;
    let k = error::ticks(k)?;
    s.tasks.get_mut(r).state = State::Sleeping { until: s.clock + k };
    s.leave_cpu();
    Ok(())
}

fn tick(s: &mut Scheduler, k: u32) -> Result<Vec<u32>> {
    let k = error::ticks(k)?;
    for _ in 0..k {
        s.tick();
    }
    Ok(Vec::new())
}

fn lock(s: &mut Scheduler, m: u32) -> Result<()> {
    let r = s.running()?;
    let m = error::object_number(m)?;
    match s.mutexes.owner(m) {
        Some(o) if o == r => Err(Failure::Relock),
        None => {
            s.mutexes.take(m, r);
            Ok(())
        }
        Some(_) => {
            if let Some(cycle) = s.mutexes.cycle(&s.tasks, r, m) {
                s.log.deadlock();
                return Err(Failure::Deadlock(cycle));
            }
            s.start_wait(r, WaitsFor::Mutex(m));
            Ok(())
        }
    }
}

fn unlock(s: &mut Scheduler, m: u32) -> Result<()> {
    let r = s.running()?;
    let m = error::object_number(m)?;
    if s.mutexes.owner(m) != Some(r) {
        return Err(Failure::NotOwner);
    }
    s.release(m);
    Ok(())
}

fn sem(s: &mut Scheduler, n: u32, count: u32) -> Result<()> {
    let n = error::object_number(n)?;
    if count > 15 {
        return Err(Failure::BadArg);
    }
    s.semaphores.create(n, count)
}

fn down(s: &mut Scheduler, n: u32) -> Result<()> {
    let r = s.running()?;
    let n = error::object_number(n)?;
    match s.semaphores.down(n)? {
        Down::Took => {}
        Down::Waits => s.start_wait(r, WaitsFor::Semaphore(n)),
    }
    Ok(())
}

fn up(s: &mut Scheduler, n: u32) -> Result<()> {
    let n = error::object_number(n)?;
    s.semaphores.exists(n)?;
    let (mutexes, tasks) = (&s.mutexes, &s.tasks);
    let woken = s.semaphores.up(n, |t| mutexes.effective(tasks, t))?;
    if let Some(w) = woken {
        s.wake(w);
    }
    Ok(())
}

fn exit(s: &mut Scheduler) -> Result<()> {
    let r = s.running()?;
    s.tasks.free(r);
    s.leave_cpu();
    for m in s.mutexes.held_by(r) {
        s.release(m);
    }
    Ok(())
}

fn prio(s: &mut Scheduler, t: u32, p: u32) -> Result<()> {
    let t = error::task_number(t)?;
    let p = error::priority(p)?;
    if !s.tasks.get(t).live() {
        return Err(Failure::NotLive);
    }
    s.tasks.get_mut(t).base = p;
    Ok(())
}

fn stat(s: &mut Scheduler, t: u32) -> Result<Vec<u32>> {
    let t = error::task_number(t)?;
    let task = *s.tasks.get(t);
    if !task.live() {
        return Ok(vec![0, 0, 0, 0]);
    }
    Ok(vec![
        task.state.code(),
        task.base,
        s.effective(t),
        s.mutexes.held_bits(t),
    ])
}
