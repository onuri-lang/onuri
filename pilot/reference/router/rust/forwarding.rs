//! What happens to a packet: header checks, local delivery, TTL, route, MTU, neighbour.
//!
//! `receive` is the whole path of one PACKET command. The order of the steps is part of the
//! router's behaviour, because each verdict is counted in a different counter of the
//! interface the packet arrived on:
//!
//! | Step | Fails with | Counted in |
//! |---|---|---|
//! | interface exists and is up, TTL and length in range | a command error | nothing |
//! | (from here on the packet counts in `rx`) | | |
//! | checksum | BAD_CHECKSUM | `bad` |
//! | access list | DENIED | `dropped` |
//! | addressed to the router | LOCAL | `local` |
//! | TTL 0 or 1 | TTL_EXCEEDED | `dropped` |
//! | route for the destination | NO_ROUTE | `dropped` |
//! | length within the MTU of the outgoing interface | TOO_BIG | `dropped` |
//! | live neighbour entry for the next hop | NO_NEIGHBOUR | `dropped` |
//! | forwarded | | `tx` of the outgoing interface |
//!
//! A packet for the router is delivered whatever its TTL: the TTL only matters to packets the
//! router passes on.

use crate::codes::{Error, MAX_LEN, MAX_TTL, Result, Verdict};
use crate::router::Router;

/// NOT(src + dst + (ttl * 65536 + len)), the sum taken modulo 2^32.
pub fn checksum(src: u32, dst: u32, ttl: u32, len: u32) -> u32 {
    !src.wrapping_add(dst).wrapping_add((ttl << 16) | len)
}

/// The header of a packet as PACKET gives it.
#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub src: u32,
    pub dst: u32,
    pub ttl: u32,
    pub len: u32,
    pub chk: u32,
}

impl Header {
    fn valid_checksum(&self) -> bool {
        checksum(self.src, self.dst, self.ttl, self.len) == self.chk
    }
}

/// Route a packet that is not for the router: TTL, route, MTU, neighbour.
fn forward(router: &mut Router, h: &Header) -> Verdict {
    if h.ttl <= 1 {
        return Verdict::TtlExceeded;
    }
    let Some(route) = router.routes.lookup(h.dst, &router.interfaces) else {
        return Verdict::NoRoute;
    };
    if h.len > router.interfaces.get(route.ifc).mtu {
        return Verdict::TooBig;
    }
    let Some(mac) = router.neighbours.resolve(route.next_hop(h.dst)) else {
        return Verdict::NoNeighbour;
    };
    let ttl = h.ttl - 1;
    router.interfaces.get_mut(route.ifc).counters.tx += 1;
    Verdict::Forwarded {
        ifc: route.ifc,
        mac,
        ttl,
        chk: checksum(h.src, h.dst, ttl, h.len),
    }
}

/// PACKET: a packet with header `h` arrives on interface `n`.
pub fn receive(router: &mut Router, n: u32, h: &Header) -> Result<Verdict> {
    router.interfaces.receiving(n)?;
    if h.ttl > MAX_TTL || h.len > MAX_LEN {
        return Err(Error::BadArg);
    }
    let verdict = if !h.valid_checksum() {
        Verdict::BadChecksum
    } else if !router.acl.permits(h.src, h.dst) {
        Verdict::Denied
    } else if router.interfaces.is_local(h.dst) {
        Verdict::Local
    } else {
        forward(router, h)
    };
    let counters = &mut router.interfaces.get_mut(n).counters;
    counters.rx += 1;
    match verdict {
        Verdict::Forwarded { .. } => {}
        Verdict::BadChecksum => counters.bad += 1,
        Verdict::Local => counters.local += 1,
        _ => counters.dropped += 1,
    }
    Ok(verdict)
}
