declare const host: any;

type Tok = { k: string; pos: number; v: number };

class CalcError {
  code: number;
  pos: number;
  constructor(code: number, pos: number) {
    this.code = code;
    this.pos = pos;
  }
}

type Node =
  | { t: "num"; v: number }
  | { t: "var"; name: number; pos: number }
  | { t: "un"; op: string; e: Node }
  | { t: "bin"; op: string; pos: number; l: Node; r: Node };

function main(): void {
  const n = host.input_len();
  const src: number[] = [];
  for (let i = 0; i < n; i++) src.push(host.input(i));

  const vars: (number | undefined)[] = new Array(26).fill(undefined);
  let okCount = 0;

  let start = 0;
  while (start <= n) {
    let end = start;
    while (end < n && src[end] !== 59 && src[end] !== 10) end++;
    runStatement(start, end);
    start = end + 1;
  }
  host.output(okCount >>> 0);

  function runStatement(s: number, e: number): void {
    let empty = true;
    for (let i = s; i < e; i++) if (src[i] !== 32) { empty = false; break; }
    if (empty) return;

    let p = s;
    let cur: Tok | null = null;

    function lex(): Tok {
      while (p < e && src[p] === 32) p++;
      if (p >= e) return { k: "eof", pos: e, v: 0 };
      const c = src[p];
      const pos = p;
      if (c >= 48 && c <= 57) {
        let v = 0;
        let over = false;
        while (p < e && src[p] >= 48 && src[p] <= 57) {
          v = v * 10 + (src[p] - 48);
          if (v > 4294967295) over = true;
          if (over) v = 4294967296;
          p++;
        }
        if (over) throw new CalcError(2, pos);
        return { k: "num", pos, v };
      }
      if (c >= 97 && c <= 122) {
        p++;
        return { k: "var", pos, v: c - 97 };
      }
      if (c === 60 || c === 62) {
        if (p + 1 < e && src[p + 1] === c) {
          p += 2;
          return { k: c === 60 ? "<<" : ">>", pos, v: 0 };
        }
        throw new CalcError(1, pos);
      }
      const ops = "|^&+-*/%~()=";
      const ch = String.fromCharCode(c);
      if (ops.indexOf(ch) >= 0) {
        p++;
        return { k: ch, pos, v: 0 };
      }
      throw new CalcError(1, pos);
    }

    function peek(): Tok {
      if (cur === null) cur = lex();
      return cur;
    }
    function take(): Tok {
      const t = peek();
      cur = null;
      return t;
    }
    function fail(t: Tok): never {
      throw new CalcError(1, t.pos);
    }

    const levels: string[][] = [["|"], ["^"], ["&"], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]];

    function parseLevel(lv: number): Node {
      if (lv >= levels.length) return parseUnary();
      let left = parseLevel(lv + 1);
      for (;;) {
        const t = peek();
        if (levels[lv].indexOf(t.k) >= 0) {
          take();
          const right = parseLevel(lv + 1);
          left = { t: "bin", op: t.k, pos: t.pos, l: left, r: right };
        } else return left;
      }
    }

    function parseUnary(): Node {
      const t = peek();
      if (t.k === "-" || t.k === "~") {
        take();
        return { t: "un", op: t.k, e: parseUnary() };
      }
      return parsePrimary();
    }

    function parsePrimary(): Node {
      const t = peek();
      if (t.k === "num") {
        take();
        return { t: "num", v: t.v };
      }
      if (t.k === "var") {
        take();
        return { t: "var", name: t.v, pos: t.pos };
      }
      if (t.k === "(") {
        take();
        const inner = parseLevel(0);
        const c = peek();
        if (c.k !== ")") fail(c);
        take();
        return inner;
      }
      fail(t);
    }

    function evalNode(nd: Node): number {
      switch (nd.t) {
        case "num":
          return nd.v;
        case "var": {
          const v = vars[nd.name];
          if (v === undefined) throw new CalcError(3, nd.pos);
          return v;
        }
        case "un": {
          const v = evalNode(nd.e);
          if (nd.op === "-") return (-v) >>> 0;
          return (~v) >>> 0;
        }
        case "bin": {
          const a = evalNode(nd.l);
          const b = evalNode(nd.r);
          switch (nd.op) {
            case "|": return (a | b) >>> 0;
            case "^": return (a ^ b) >>> 0;
            case "&": return (a & b) >>> 0;
            case "<<": return b >= 32 ? 0 : (a << b) >>> 0;
            case ">>": return b >= 32 ? 0 : a >>> b;
            case "+": return (a + b) >>> 0;
            case "-": return (a - b) >>> 0;
            case "*": return Math.imul(a, b) >>> 0;
            case "/":
              if (b === 0) throw new CalcError(4, nd.pos);
              return Math.floor(a / b) >>> 0;
            case "%":
              if (b === 0) throw new CalcError(4, nd.pos);
              return (a % b) >>> 0;
          }
          return 0;
        }
      }
    }

    try {
      let assignVar = -1;
      const t1 = peek();
      if (t1.k === "var") {
        const saveP = p;
        take();
        const t2 = peek();
        if (t2.k === "=") {
          take();
          assignVar = t1.v;
        } else {
          // restore
          p = saveP;
          cur = t1;
        }
      }
      const expr = parseLevel(0);
      const endTok = peek();
      if (endTok.k !== "eof") fail(endTok);

      const val = evalNode(expr);
      if (assignVar >= 0) {
        vars[assignVar] = val;
      } else {
        host.output(0);
        host.output(val >>> 0);
      }
      okCount++;
    } catch (err) {
      if (err instanceof CalcError) {
        host.output(1);
        host.output(err.code);
        host.output(err.pos >>> 0);
      } else {
        throw err;
      }
    }
  }
}

main();
