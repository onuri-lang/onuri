// The router's state and the dispatch of every command.
//
// Each command has a handler method below. A handler makes the checks of its command in the
// order of the task text and throws CommandError on the first one that fails, before it
// changes anything; otherwise it returns the words the command outputs, status first.
//
// The opcodes and their operand counts are in reader.ts (ARITY); run() maps each opcode to
// its handler.

import { AccessList } from "./acl.ts";
import { CommandError, NO_ROUTE, OK } from "./codes.ts";
import { Header, receive } from "./forwarding.ts";
import { Interfaces } from "./interfaces.ts";
import { NeighbourCache } from "./neighbours.ts";
import { RouteTable } from "./routes.ts";

/** The interfaces, the routing table, the neighbour cache and the access list. */
export class Router {
  interfaces = new Interfaces();
  routes = new RouteTable();
  neighbours = new NeighbourCache();
  acl = new AccessList();

  // --- configuration -------------------------------------------------------------------

  /** IFUP i addr mtu: configure interface i and bring it up. */
  ifup(a: number[]): number[] {
    this.interfaces.configure(a[0], a[1], a[2]);
    return [OK];
  }

  /** IFDOWN i: take interface i down; it keeps its address and counters. */
  ifdown(a: number[]): number[] {
    this.interfaces.shut(a[0]);
    return [OK];
  }

  /** ROUTE p l i gw: add a route to p/l out of interface i via gw (0: attached). */
  route(a: number[]): number[] {
    this.routes.add(a[0], a[1], a[2], a[3], this.interfaces);
    return [OK];
  }

  /** UNROUTE p l: remove the route to p/l. */
  unroute(a: number[]): number[] {
    this.routes.remove(a[0], a[1]);
    return [OK];
  }

  /** NEIGH addr mac: learn (or refresh) a neighbour entry at the current time. */
  neigh(a: number[]): number[] {
    this.neighbours.learn(a[0], a[1]);
    return [OK];
  }

  /** TICK n: move the clock; neighbour entries age with it. */
  tick(a: number[]): number[] {
    this.neighbours.tick(a[0]);
    return [OK];
  }

  /** ACL action sp sl dp dl: append a rule to the access list. */
  aclAdd(a: number[]): number[] {
    this.acl.add(a[0], a[1], a[2], a[3], a[4]);
    return [OK];
  }

  // --- traffic -------------------------------------------------------------------------

  /** PACKET i src dst ttl len chk: a packet arrives on interface i. */
  packet(a: number[]): number[] {
    const header = new Header(a[1], a[2], a[3], a[4], a[5]);
    return receive(this, a[0], header);
  }

  // --- queries -------------------------------------------------------------------------

  /** STATS i: the counters of interface i. */
  stats(a: number[]): number[] {
    return [OK, ...this.interfaces.stats(a[0])];
  }

  /** LOOKUP addr: the interface and gateway of the route for addr. */
  lookup(a: number[]): number[] {
    const route = this.routes.lookup(a[0], this.interfaces);
    if (route === null) throw new CommandError(NO_ROUTE);
    return [OK, route.ifc, route.gateway];
  }

  /** ROUTES: every route, longest prefix first. */
  listRoutes(): number[] {
    return [OK, ...this.routes.listing()];
  }

  /** NEIGHBOURS: every live neighbour entry, by address. */
  listNeighbours(): number[] {
    return [OK, ...this.neighbours.listing()];
  }

  /** Runs one command; the words it outputs, status first. */
  run(op: number, a: number[]): number[] {
    this.neighbours.rebuild();
    try {
      return this.dispatch(op, a);
    } catch (e) {
      if (!(e instanceof CommandError)) throw e;
      return [e.code];
    }
  }

  private dispatch(op: number, a: number[]): number[] {
    switch (op) {
      case 1:
        return this.ifup(a);
      case 2:
        return this.ifdown(a);
      case 3:
        return this.route(a);
      case 4:
        return this.unroute(a);
      case 5:
        return this.neigh(a);
      case 6:
        return this.tick(a);
      case 7:
        return this.packet(a);
      case 8:
        return this.stats(a);
      case 9:
        return this.lookup(a);
      case 10:
        return this.listRoutes();
      case 11:
        return this.listNeighbours();
      case 12:
        return this.aclAdd(a);
    }
    throw new Error(`opcode ${op} passed the reader`);
  }

  /** The words output at the end of the run. */
  report(): number[] {
    return this.interfaces.report();
  }
}
