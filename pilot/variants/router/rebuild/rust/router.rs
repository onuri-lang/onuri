//! The router's state and the dispatch of every command.
//!
//! Each command makes its checks in the order of the task text and returns the first error
//! before it changes anything; otherwise it returns the words it outputs after the status.

use crate::acl::AccessList;
use crate::codes::{Error, Result};
use crate::forwarding;
use crate::interfaces::Interfaces;
use crate::neighbours::NeighbourCache;
use crate::reader::Command;
use crate::routes::RouteTable;

/// The interfaces, the routing table, the neighbour cache and the access list.
#[derive(Debug, Default)]
pub struct Router {
    pub interfaces: Interfaces,
    pub routes: RouteTable,
    pub neighbours: NeighbourCache,
    pub acl: AccessList,
}

impl Router {
    pub fn new() -> Self {
        Router {
            interfaces: Interfaces::new(),
            routes: RouteTable::new(),
            neighbours: NeighbourCache::new(),
            acl: AccessList::new(),
        }
    }

    /// Runs one command: the words it outputs, status first.
    pub fn run(&mut self, cmd: &Command) -> Vec<u32> {
        match self.execute(cmd) {
            Ok(words) => words,
            Err(e) => vec![e.code()],
        }
    }

    /// The words a command outputs; for every command but PACKET they follow status 0.
    fn execute(&mut self, cmd: &Command) -> Result<Vec<u32>> {
        self.neighbours.rebuild();
        let mut out = vec![0];
        match *cmd {
            Command::IfUp { i, addr, mtu } => self.interfaces.configure(i, addr, mtu)?,
            Command::IfDown { i } => self.interfaces.shut(i)?,
            Command::Route(route) => self.routes.add(route, &self.interfaces)?,
            Command::Unroute { prefix, len } => self.routes.remove(prefix, len)?,
            Command::Neigh { addr, mac } => self.neighbours.learn(addr, mac)?,
            Command::Tick { n } => self.neighbours.tick(n)?,
            Command::Acl(rule) => self.acl.add(rule)?,
            Command::Packet { i, header } => {
                // A packet's verdict is its status word.
                return Ok(forwarding::receive(self, i, &header)?.words());
            }
            Command::Stats { i } => out.extend(self.interfaces.stats(i)?),
            Command::Lookup { addr } => {
                let route = self
                    .routes
                    .lookup(addr, &self.interfaces)
                    .ok_or(Error::NoRoute)?;
                out.extend([route.ifc, route.gateway]);
            }
            Command::Routes => out.extend(self.routes.listing()),
            Command::Neighbours => out.extend(self.neighbours.listing()),
        }
        Ok(out)
    }

    /// The words output at the end of the run.
    pub fn report(&self) -> Vec<u32> {
        self.interfaces.report()
    }
}
