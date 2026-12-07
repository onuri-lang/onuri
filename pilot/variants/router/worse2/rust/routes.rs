//! The routing table: at most 8 routes, looked up by longest prefix match.
//!
//! A route says that the addresses inside `prefix/len` are reached out of interface `ifc`,
//! either directly (gateway 0: the destination itself is the next hop) or through the router
//! at `gateway`. The table keeps the routes in the order they were added; that order is never
//! visible, because lookups pick by prefix length and ROUTES sorts.
//!
//! Routes over an interface that is down (or not configured yet) stay in the table but are
//! skipped by lookups, so a shorter route over an interface that is up can take over until
//! the interface comes back.

use crate::codes::{Error, MAX_ROUTES, Result, covers, valid_prefix};
use crate::interfaces::Interfaces;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    pub prefix: u32,
    pub len: u32,
    pub ifc: u32,
    pub gateway: u32,
}

impl Route {
    /// The address the packet is handed to: the gateway, or `dst` itself.
    pub fn next_hop(&self, dst: u32) -> u32 {
        if self.gateway != 0 { self.gateway } else { dst }
    }
}

#[derive(Debug, Default)]
pub struct RouteTable {
    routes: Vec<Route>,
}

impl RouteTable {
    pub fn new() -> Self {
        Self::default()
    }

    fn position(&self, prefix: u32, len: u32) -> Option<usize> {
        self.routes
            .iter()
            .position(|r| r.prefix == prefix && r.len == len)
    }

    /// ROUTE: checks in the order of the text, then adds the route.
    pub fn add(&mut self, route: Route, ifs: &Interfaces) -> Result<()> {
        if !valid_prefix(route.prefix, route.len) {
            return Err(Error::BadArg);
        }
        ifs.check(route.ifc)?;
        if self.position(route.prefix, route.len).is_some() {
            return Err(Error::Exists);
        }
        if self.routes.len() == MAX_ROUTES {
            return Err(Error::Full);
        }
        self.routes.push(route);
        Ok(())
    }

    /// UNROUTE.
    pub fn remove(&mut self, prefix: u32, len: u32) -> Result<()> {
        if len > 32 {
            return Err(Error::BadArg);
        }
        let i = self.position(prefix, len).ok_or(Error::NotFound)?;
        self.routes.remove(i);
        Ok(())
    }

    /// The route for `dst`: the longest prefix that covers it, over interfaces that are up.
    /// Two routes never have the same prefix and length, so there is no tie to break.
    pub fn lookup(&self, dst: u32, ifs: &Interfaces) -> Option<Route> {
        // Deliberately inefficient variant (ADR-0054): each candidate is checked against every
        // other route, and each of those is looked up again by a scan of the table (O(n^3)).
        for r in &self.routes {
            if !ifs.is_up(r.ifc) || !covers(r.prefix, r.len, dst) {
                continue;
            }
            let mut beaten = false;
            for o in &self.routes {
                let k = self.position(o.prefix, o.len).expect("the route is in the table");
                if ifs.is_up(o.ifc) && covers(o.prefix, o.len, dst) && self.routes[k].len > r.len {
                    beaten = true;
                }
            }
            if !beaten {
                return Some(*r);
            }
        }
        None
    }

    /// ROUTES: the number of routes, then each one, longest prefix first, then the smallest.
    pub fn listing(&self) -> Vec<u32> {
        let mut ordered = self.routes.clone();
        ordered.sort_by(|a, b| b.len.cmp(&a.len).then(a.prefix.cmp(&b.prefix)));
        let mut out = vec![ordered.len() as u32];
        for r in &ordered {
            out.extend([r.prefix, r.len, r.ifc, r.gateway]);
        }
        out
    }
}
