//! The router's interfaces: their addresses, MTUs, state and counters.
//!
//! Interfaces are numbered 1 to 4. One is "configured" once IFUP has succeeded on it, and
//! stays configured (IFDOWN only takes it down). Counters are kept per interface for the
//! whole run and are reported by STATS and at the end.
//!
//! Which packets count where:
//! - `rx`: every packet that got past the interface and range checks of PACKET;
//! - `tx`: counted on the outgoing interface when a packet is forwarded;
//! - `local`: the packet was for the router (one of its addresses, or broadcast);
//! - `bad`: the packet's checksum was wrong;
//! - `dropped`: denied, TTL exceeded, no route, too big, no neighbour.

use crate::codes::{BROADCAST, Error, INTERFACES, MAX_MTU, MIN_MTU, Result};

/// What happened to the packets of one interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counters {
    pub rx: u32,
    pub tx: u32,
    pub local: u32,
    pub bad: u32,
    pub dropped: u32,
}

impl Counters {
    /// The counters in the order STATS and the final report use.
    pub fn words(&self) -> [u32; 5] {
        [self.rx, self.tx, self.local, self.bad, self.dropped]
    }
}

/// One port of the router.
#[derive(Debug, Clone, Copy, Default)]
pub struct Interface {
    pub addr: u32,
    pub mtu: u32,
    pub up: bool,
    pub counters: Counters,
}

impl Interface {
    /// Address 0 is refused by IFUP, so a non-zero address means IFUP succeeded.
    pub fn configured(&self) -> bool {
        self.addr != 0
    }
}

/// The four interfaces; `ports[0]` is unused so that interface `n` is `ports[n]`.
#[derive(Debug, Default)]
pub struct Interfaces {
    ports: [Interface; 5],
}

impl Interfaces {
    pub fn new() -> Self {
        Self::default()
    }

    /// Error BAD_IF unless `n` names an interface.
    pub fn check(&self, n: u32) -> Result<usize> {
        if n == 0 || n > INTERFACES {
            return Err(Error::BadIf);
        }
        Ok(n as usize)
    }

    pub fn get(&self, n: u32) -> &Interface {
        &self.ports[n as usize]
    }

    pub fn get_mut(&mut self, n: u32) -> &mut Interface {
        &mut self.ports[n as usize]
    }

    /// The interface a packet arrives on: it must exist and be up.
    pub fn receiving(&self, n: u32) -> Result<()> {
        let i = self.check(n)?;
        if !self.ports[i].up {
            return Err(Error::IfDown);
        }
        Ok(())
    }

    pub fn is_up(&self, n: u32) -> bool {
        self.check(n).is_ok() && self.ports[n as usize].up
    }

    /// IFUP: set the address and MTU and bring the interface up.
    pub fn configure(&mut self, n: u32, addr: u32, mtu: u32) -> Result<()> {
        let i = self.check(n)?;
        if addr == 0 || addr == BROADCAST || !(MIN_MTU..=MAX_MTU).contains(&mtu) {
            return Err(Error::BadArg);
        }
        let taken = (1..self.ports.len()).any(|j| j != i && self.ports[j].addr == addr);
        if taken {
            return Err(Error::Exists);
        }
        let port = &mut self.ports[i];
        port.addr = addr;
        port.mtu = mtu;
        port.up = true;
        Ok(())
    }

    /// IFDOWN: take an interface that is up down.
    pub fn shut(&mut self, n: u32) -> Result<()> {
        let i = self.check(n)?;
        if !self.ports[i].up {
            return Err(Error::IfDown);
        }
        self.ports[i].up = false;
        Ok(())
    }

    /// Whether a packet for `dst` is for the router: broadcast, or the address of any
    /// interface that is up, whichever interface the packet arrived on.
    pub fn is_local(&self, dst: u32) -> bool {
        if dst == BROADCAST {
            return true;
        }
        self.ports[1..].iter().any(|p| p.up && p.addr == dst)
    }

    /// STATS.
    pub fn stats(&self, n: u32) -> Result<[u32; 5]> {
        let i = self.check(n)?;
        Ok(self.ports[i].counters.words())
    }

    /// The final report: number and counters of every configured interface.
    pub fn report(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for (n, port) in self.ports.iter().enumerate().skip(1) {
            if port.configured() {
                out.push(n as u32);
                out.extend(port.counters.words());
            }
        }
        out
    }
}
