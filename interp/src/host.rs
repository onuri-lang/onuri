//! Simulated hosts (spec/ir-v0.md section 7). Stage 0 has `host.embedded`.

use std::collections::HashMap;

use crate::interp::{Ext, Host, Val};

#[derive(Debug, Clone, PartialEq)]
pub struct MmioEvent {
    pub t_ms: u64,
    pub write: bool,
    pub addr: u64,
    pub value: u64,
}

/// Simulated microcontroller: one periodic timer interrupt and MMIO with an access log.
///
/// Externs: `@timer_start(u32 period_ms, u32 irq) -> unit`, `@wfi() -> unit`.
/// `wfi` advances the clock to the next tick and runs the timer's handler.
/// The run halts after `max_ticks` ticks.
pub struct EmbeddedHost {
    pub now_ms: u64,
    pub max_ticks: u64,
    pub ticks: u64,
    pub mmio_log: Vec<MmioEvent>,
    timer: Option<(u64, u32)>,
    regs: HashMap<u64, u64>,
}

impl EmbeddedHost {
    pub fn new(max_ticks: u64) -> Self {
        EmbeddedHost {
            now_ms: 0,
            max_ticks,
            ticks: 0,
            mmio_log: Vec::new(),
            timer: None,
            regs: HashMap::new(),
        }
    }
}

fn u(v: &Val) -> Result<u64, String> {
    match v {
        Val::Int { v, .. } => Ok(*v),
        other => Err(format!("expected an integer argument, got {other:?}")),
    }
}

impl Host for EmbeddedHost {
    fn call(&mut self, name: &str, args: &[Val]) -> Result<Ext, String> {
        match (name, args) {
            ("timer_start", [period, irq]) => {
                let period = u(period)?;
                if period == 0 {
                    return Err("timer period must be > 0".into());
                }
                self.timer = Some((period, u(irq)? as u32));
                Ok(Ext::Ret(Val::Unit))
            }
            ("wfi", []) => {
                let Some((period, irq)) = self.timer else {
                    return Ok(Ext::Halt);
                };
                if self.ticks >= self.max_ticks {
                    return Ok(Ext::Halt);
                }
                self.ticks += 1;
                self.now_ms = self.ticks * period;
                Ok(Ext::Interrupts(vec![irq]))
            }
            _ => Err(format!(
                "host.embedded has no extern `{name}` taking {} argument(s)",
                args.len()
            )),
        }
    }

    fn mmio_read(&mut self, addr: u64, _bits: u8) -> u64 {
        let v = *self.regs.get(&addr).unwrap_or(&0);
        self.mmio_log.push(MmioEvent {
            t_ms: self.now_ms,
            write: false,
            addr,
            value: v,
        });
        v
    }

    fn mmio_write(&mut self, addr: u64, value: u64) {
        self.regs.insert(addr, value);
        self.mmio_log.push(MmioEvent {
            t_ms: self.now_ms,
            write: true,
            addr,
            value,
        });
    }
}
