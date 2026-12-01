type Tok = { kind: string; val: number; pos: number };

const LEVELS: string[][] = [["|"], ["^"], ["&"], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]];

class CalcError {
  code: number;
  pos: number;
  constructor(code: number, pos: number) {
    this.code = code;
    this.pos = pos;
  }
}

function isDigit(b: number): boolean {
  return b >= 48 && b <= 57;
}

function tokenize(src: number[], start: number, end: number): Tok[] {
  const toks: Tok[] = [];
  let i = start;
  while (i < end) {
    const b = src[i];
    const c = String.fromCharCode(b);
    if (b === 32) {
      i++;
    } else if (isDigit(b)) {
      let v = 0;
      let big = false;
      let j = i;
      while (j < end && isDigit(src[j])) {
        v = v * 10 + (src[j] - 48);
        if (v > 0xffffffff) big = true;
        if (big) v = 0x100000000;
        j++;
      }
      if (big) {
        toks.push({ kind: "bad", val: 2, pos: i });
        break;
      }
      toks.push({ kind: "num", val: v, pos: i });
      i = j;
    } else if (b >= 97 && b <= 122) {
      toks.push({ kind: "var", val: b - 97, pos: i });
      i++;
    } else if ((c === "<" || c === ">") && i + 1 < end && src[i + 1] === b) {
      toks.push({ kind: c + c, val: 0, pos: i });
      i += 2;
    } else if ("|^&+-*/%~()=".includes(c)) {
      toks.push({ kind: c, val: 0, pos: i });
      i++;
    } else {
      toks.push({ kind: "bad", val: 1, pos: i });
      break;
    }
  }
  toks.push({ kind: "end", val: 0, pos: end });
  return toks;
}

function apply(op: string, a: number, b: number, pos: number): number {
  switch (op) {
    case "|":
      return (a | b) >>> 0;
    case "^":
      return (a ^ b) >>> 0;
    case "&":
      return (a & b) >>> 0;
    case "<<":
      return b >= 32 ? 0 : (a << b) >>> 0;
    case ">>":
      return b >= 32 ? 0 : a >>> b;
    case "+":
      return (a + b) >>> 0;
    case "-":
      return (a - b) >>> 0;
    case "*":
      return Math.imul(a, b) >>> 0;
  }
  if (b === 0) throw new CalcError(4, pos);
  return op === "/" ? Math.floor(a / b) : a % b;
}

class Parser {
  toks: Tok[];
  at = 0;
  vars: (number | null)[];
  evaluate: boolean;
  constructor(toks: Tok[], vars: (number | null)[], evaluate: boolean) {
    this.toks = toks;
    this.vars = vars;
    this.evaluate = evaluate;
  }

  peek(): Tok {
    return this.toks[this.at];
  }

  fail(): never {
    const t = this.peek();
    throw new CalcError(t.kind === "bad" ? t.val : 1, t.pos);
  }

  binary(level: number): number {
    if (level === LEVELS.length) return this.unary();
    let left = this.binary(level + 1);
    while (LEVELS[level].includes(this.peek().kind)) {
      const op = this.peek();
      this.at++;
      const right = this.binary(level + 1);
      if (this.evaluate) left = apply(op.kind, left, right, op.pos);
    }
    return left;
  }

  unary(): number {
    const t = this.peek();
    if (t.kind === "-" || t.kind === "~") {
      this.at++;
      const v = this.unary();
      return t.kind === "-" ? (0 - v) >>> 0 : ~v >>> 0;
    }
    if (t.kind === "num") {
      this.at++;
      return t.val;
    }
    if (t.kind === "var") {
      this.at++;
      const v = this.vars[t.val];
      if (v === null) {
        if (this.evaluate) throw new CalcError(3, t.pos);
        return 0;
      }
      return v;
    }
    if (t.kind === "(") {
      this.at++;
      const v = this.binary(0);
      if (this.peek().kind !== ")") this.fail();
      this.at++;
      return v;
    }
    return this.fail();
  }

  statement(assign: boolean): number {
    this.at = assign ? 2 : 0;
    const v = this.binary(0);
    if (this.peek().kind !== "end") this.fail();
    return v;
  }
}

function main(): void {
  const n = host.input_len();
  const src: number[] = [];
  for (let i = 0; i < n; i++) src.push(host.input(i));
  const vars: (number | null)[] = new Array(26).fill(null);
  let good = 0;
  let start = 0;
  for (let i = 0; i <= n; i++) {
    if (i < n && src[i] !== 59 && src[i] !== 10) continue;
    const toks = tokenize(src, start, i);
    start = i + 1;
    if (toks.length === 1) continue;
    const assign = toks[0].kind === "var" && toks[1].kind === "=";
    let v = 0;
    try {
      new Parser(toks, vars, false).statement(assign);
      v = new Parser(toks, vars, true).statement(assign);
    } catch (e) {
      if (!(e instanceof CalcError)) throw e;
      host.output(1);
      host.output(e.code);
      host.output(e.pos);
      continue;
    }
    good++;
    if (assign) {
      vars[toks[0].val] = v;
    } else {
      host.output(0);
      host.output(v);
    }
  }
  host.output(good);
}

main();
