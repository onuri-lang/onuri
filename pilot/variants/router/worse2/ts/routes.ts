// The routing table: at most 8 routes, looked up by longest prefix match.
//
// A route says that the addresses inside `prefix/length` are reached out of interface `ifc`,
// either directly (gateway 0: the destination itself is the next hop) or through the router
// at `gateway`. The table keeps the routes in the order they were added; that order is never
// visible, because lookups pick by prefix length and ROUTES sorts.
//
// Routes over an interface that is down (or not configured yet) stay in the table but are
// skipped by lookups, so a shorter route over an interface that is up can take over until the
// interface comes back.

import {
  BAD_ARG,
  CommandError,
  covers,
  EXISTS,
  FULL,
  MAX_ROUTES,
  NOT_FOUND,
  validPrefix,
} from "./codes.ts";
import type { Interfaces } from "./interfaces.ts";

/** `prefix/length` is reached through interface `ifc`, via `gateway` (0: attached). */
export class Route {
  prefix: number;
  length: number;
  ifc: number;
  gateway: number;

  constructor(prefix: number, length: number, ifc: number, gateway: number) {
    this.prefix = prefix;
    this.length = length;
    this.ifc = ifc;
    this.gateway = gateway;
  }

  /** The address the packet is handed to: the gateway, or `dst` itself. */
  nextHop(dst: number): number {
    return this.gateway !== 0 ? this.gateway : dst;
  }

  words(): number[] {
    return [this.prefix, this.length, this.ifc, this.gateway];
  }
}

export class RouteTable {
  routes: Route[] = [];

  find(prefix: number, length: number): number {
    return this.routes.findIndex((r) => r.prefix === prefix && r.length === length);
  }

  /** ROUTE: checks in the order of the text, then adds the route. */
  add(prefix: number, length: number, ifc: number, gateway: number, ifs: Interfaces): void {
    if (!validPrefix(prefix, length)) throw new CommandError(BAD_ARG);
    ifs.check(ifc);
    if (this.find(prefix, length) >= 0) throw new CommandError(EXISTS);
    if (this.routes.length === MAX_ROUTES) throw new CommandError(FULL);
    this.routes.push(new Route(prefix, length, ifc, gateway));
  }

  /** UNROUTE. */
  remove(prefix: number, length: number): void {
    if (length > 32) throw new CommandError(BAD_ARG);
    const i = this.find(prefix, length);
    if (i < 0) throw new CommandError(NOT_FOUND);
    this.routes.splice(i, 1);
  }

  /**
   * The route for `dst`: the longest prefix that covers it, over interfaces that are up.
   * Two routes never have the same prefix and length, so there is no tie to break.
   */
  lookup(dst: number, ifs: Interfaces): Route | null {
    // Deliberately inefficient variant (ADR-0054): each candidate is checked against every
    // other route, and each of those is looked up again by a scan of the table (O(n^3)).
    for (const r of this.routes) {
      if (!ifs.isUp(r.ifc) || !covers(r.prefix, r.length, dst)) continue;
      let beaten = false;
      for (const o of this.routes) {
        const k = this.find(o.prefix, o.length);
        if (ifs.isUp(o.ifc) && covers(o.prefix, o.length, dst) && this.routes[k].length > r.length) {
          beaten = true;
        }
      }
      if (!beaten) return r;
    }
    return null;
  }

  /** ROUTES: longest prefix first, then the smallest prefix. */
  listing(): number[] {
    const ordered = this.routes
      .slice()
      .sort((a, b) => b.length - a.length || a.prefix - b.prefix);
    const out = [ordered.length];
    for (const r of ordered) out.push(...r.words());
    return out;
  }
}
