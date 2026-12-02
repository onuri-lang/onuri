declare const host: any;

type Tok = { k: string; pos: number; v: number; code: number };
type Node =
  | { t: "num"; v: number }
  | { t: "var"; name: number; pos: number }
  | { t: "un"; op: string; a: Node }
  | { t: "bin"; op: string; pos: number; a: Node; b: Node };

class ParseErr {
  code: number;
  pos: number;
  constructor(code: number, pos: number) {
    this.code = code;
    this.pos = pos;
  }
}

function tokenize(src: number[], s: number, e: number): Tok[] {
  const toks: Tok[] = [];
  let i = s;
  while (true) {
    while (i < e && src[i] === 32) i++;
    if (i >= e) {
      toks.push({ k: "end", pos: e, v: 0, code: 0 });
      return toks;
    }
    const c = src[i];
    if (c >= 48 && c <= 57) {
      const start = i;
      let v = 0;
      let big = false;
      while (i < e && src[i] >= 48 && src[i] <= 57) {
        if (!big) {
          v = v * 10 + (src[i] - 48);
          if (v > 4294967295) big = true;
        }
        i++;
      }
      if (big) {
        toks.push({ k: "err", pos: start, v: 0, code: 2 });
        return toks;
      }
      toks.push({ k: "num", pos: start, v: v, code: 0 });
      continue;
    }
    if (c >= 97 && c <= 122) {
      toks.push({ k: "var", pos: i, v: c - 97, code: 0 });
      i++;
      continue;
    }
    if (c === 60 || c === 62) {
      if (i + 1 < e && src[i + 1] === c) {
        toks.push({ k: c === 60 ? "<<" : ">>", pos: i, v: 0, code: 0 });
        i += 2;
        continue;
      }
      toks.push({ k: "err", pos: i, v: 0, code: 1 });
      return toks;
    }
    const ch = String.fromCharCode(c);
    if ("|^&+-*/%~()=".indexOf(ch) >= 0) {
      toks.push({ k: ch, pos: i, v: 0, code: 0 });
      i++;
      continue;
    }
    toks.push({ k: "err", pos: i, v: 0, code: 1 });
    return toks;
  }
}

class Parser {
  toks: Tok[];
  p: number;
  constructor(toks: Tok[]) {
    this.toks = toks;
    this.p = 0;
  }
  peek(): Tok {
    const t = this.toks[this.p];
    if (t.k === "err") throw new ParseErr(t.code, t.pos);
    return t;
  }
  fail(): never {
    const t = this.toks[this.p];
    throw new ParseErr(t.k === "err" ? t.code : 1, t.pos);
  }
  binLevel(ops: string[], next: () => Node): Node {
    let a = next();
    while (true) {
      const t = this.peek();
      if (ops.indexOf(t.k) >= 0) {
        this.p++;
        const b = next();
        a = { t: "bin", op: t.k, pos: t.pos, a, b };
      } else return a;
    }
  }
  expr(): Node {
    return this.binLevel(["|"], () => this.xor());
  }
  xor(): Node {
    return this.binLevel(["^"], () => this.and());
  }
  and(): Node {
    return this.binLevel(["&"], () => this.shift());
  }
  shift(): Node {
    return this.binLevel(["<<", ">>"], () => this.add());
  }
  add(): Node {
    return this.binLevel(["+", "-"], () => this.mul());
  }
  mul(): Node {
    return this.binLevel(["*", "/", "%"], () => this.unary());
  }
  unary(): Node {
    const t = this.peek();
    if (t.k === "-" || t.k === "~") {
      this.p++;
      const a = this.unary();
      return { t: "un", op: t.k, a };
    }
    return this.primary();
  }
  primary(): Node {
    const t = this.peek();
    if (t.k === "num") {
      this.p++;
      return { t: "num", v: t.v };
    }
    if (t.k === "var") {
      this.p++;
      return { t: "var", name: t.v, pos: t.pos };
    }
    if (t.k === "(") {
      this.p++;
      const e = this.expr();
      const c = this.peek();
      if (c.k !== ")") this.fail();
      this.p++;
      return e;
    }
    this.fail();
  }
  expectEnd(): void {
    const t = this.peek();
    if (t.k !== "end") this.fail();
  }
}

const vars: (number | undefined)[] = new Array(26).fill(undefined);

function evalNode(n: Node): number {
  switch (n.t) {
    case "num":
      return n.v;
    case "var": {
      const v = vars[n.name];
      if (v === undefined) throw new ParseErr(3, n.pos);
      return v;
    }
    case "un": {
      const a = evalNode(n.a);
      if (n.op === "-") return (0 - a) >>> 0;
      return ~a >>> 0;
    }
    case "bin": {
      const a = evalNode(n.a);
      const b = evalNode(n.b);
      switch (n.op) {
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
        case "/":
          if (b === 0) throw new ParseErr(4, n.pos);
          return Math.floor(a / b) >>> 0;
        case "%":
          if (b === 0) throw new ParseErr(4, n.pos);
          return (a % b) >>> 0;
      }
      return 0;
    }
  }
}

function main(): void {
  const len = host.input_len();
  const src: number[] = [];
  for (let i = 0; i < len; i++) src.push(host.input(i));
  let ok = 0;
  let s = 0;
  while (s <= len) {
    let e = s;
    while (e < len && src[e] !== 59 && src[e] !== 10) e++;
    const toks = tokenize(src, s, e);
    if (toks[0].k !== "end") {
      try {
        const p = new Parser(toks);
        let assign = -1;
        if (toks.length >= 2 && toks[0].k === "var" && toks[1].k === "=") {
          assign = toks[0].v;
          p.p = 2;
        }
        const node = p.expr();
        p.expectEnd();
        const v = evalNode(node);
        if (assign >= 0) {
          vars[assign] = v;
        } else {
          host.output(0);
          host.output(v);
        }
        ok++;
      } catch (err) {
        if (err instanceof ParseErr) {
          host.output(1);
          host.output(err.code);
          host.output(err.pos);
        } else throw err;
      }
    }
    s = e + 1;
  }
  host.output(ok);
}

main();
