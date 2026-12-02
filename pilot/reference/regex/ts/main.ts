// regex: parses the pattern, then searches each subject with the step budget.

import { RegexError } from "./errors.ts";
import { search } from "./matcher.ts";
import { parse } from "./parser.ts";
import { read } from "./reader.ts";

function main(): void {
  const { pattern, budget, subjects } = read();
  let node, groups;
  try {
    [node, groups] = parse(pattern);
  } catch (e) {
    if (!(e instanceof RegexError)) throw e;
    host.output(e.code);
    host.output(e.pos);
    return;
  }
  host.output(0);
  host.output(groups);
  for (const s of subjects) for (const v of search(node, groups, s, budget)) host.output(v);
}

main();
