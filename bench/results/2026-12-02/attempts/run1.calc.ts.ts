declare const host: any;

type Tok = { t: string; v: number; s: number; e: number };
type Node =
  | { k: "num"; v: number }
  | { k: "var"; name: number; p: number }
  | { k: "un"; op: string; a: Node }
  | { k: "bin"; op: string; p: number; a: Node; b: Node };

class CalcError {
  code: number;
  pos: number;
  constructor(code: number, pos: number) {
    this.code = code;
    this.pos = pos;
  }
}

function main(): void {
  const n: number = host.input_len();
  const src: number[] = [];
  for (let i = 0; i < n; i++) src.push(host.input(i));

  const vars: (number | undefined)[] = new Array(26).fill(undefined);
  let okCount = 0;

  let start = 0;
  while (start <= n) {
    let end = start;
    while (end < n && src[end] !== 59 && src[end] !== 10) end++;
    // statement is [start, end)
    let nonEmpty = false;
    for (let i = start; i < end; i++) if (src[i] !== 32) { nonEmpty = true; break; }
    if (nonEmpty) {
      const S = start;
      const E = end;

      const lex = (pos: number): Tok => {
        while (pos < E && src[pos] === 32) pos++;
        if (pos >= E) return { t: "end", v: 0, s: E, e: E };
        const c = src[pos];
        if (c >= 48 && c <= 57) {
          let p = pos;
          let val = 0;
          let big = false;
          while (p < E && src[p] >= 48 && src[p] <= 57) {
            if (!big) {
              val = val * 10 + (src[p] - 48);
              if (val > 4294967295) big = true;
            }
            p++;
          }
          if (big) throw new CalcError(2, pos);
          return { t: "num", v: val, s: pos, e: p };
        }
        if (c >= 97 && c <= 122) return { t: "var", v: c - 97, s: pos, e: pos + 1 };
        if (c === 60 || c === 62) {
          if (pos + 1 < E && src[pos + 1] === c) {
            return { t: c === 60 ? "<<" : ">>", v: 0, s: pos, e: pos + 2 };
          }
          throw new CalcError(1, pos);
        }
        const ops = "|^&+-*/%~()=";
        const ch = String.fromCharCode(c);
        if (ops.indexOf(ch) >= 0) return { t: ch, v: 0, s: pos, e: pos + 1 };
        throw new CalcError(1, pos);
      };

      let cur: Tok = { t: "end", v: 0, s: E, e: E };
      const advance = (): void => {
        cur = lex(cur.e);
      };
      const fail = (): never => {
        throw new CalcError(1, cur.s);
      };

      const levels: string[][] = [["|"], ["^"], ["&"], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]];

      const parseUnary = (): Node => {
        if (cur.t === "-" || cur.t === "~") {
          const op = cur.t;
          advance();
          return { k: "un", op, a: parseUnary() };
        }
        if (cur.t === "num") {
          const v = cur.v;
          advance();
          return { k: "num", v };
        }
        if (cur.t === "var") {
          const node: Node = { k: "var", name: cur.v, p: cur.s };
          advance();
          return node;
        }
        if (cur.t === "(") {
          advance();
          const inner = parseLevel(0);
          if (cur.t !== ")") fail();
          advance();
          return inner;
        }
        return fail();
      };

      const parseLevel = (lv: number): Node => {
        if (lv >= levels.length) return parseUnary();
        let left = parseLevel(lv + 1);
        while (levels[lv].indexOf(cur.t) >= 0) {
          const op = cur.t;
          const p = cur.s;
          advance();
          const right = parseLevel(lv + 1);
          left = { k: "bin", op, p, a: left, b: right };
        }
        return left;
      };

      const evalNode = (node: Node): number => {
        switch (node.k) {
          case "num":
            return node.v;
          case "var": {
            const v = vars[node.name];
            if (v === undefined) throw new CalcError(3, node.p);
            return v;
          }
          case "un": {
            const a = evalNode(node.a);
            return node.op === "-" ? (-a) >>> 0 : (~a) >>> 0;
          }
          case "bin": {
            const a = evalNode(node.a);
            const b = evalNode(node.b);
            switch (node.op) {
              case "|": return (a | b) >>> 0;
              case "^": return (a ^ b) >>> 0;
              case "&": return (a & b) >>> 0;
              case "<<": return b >= 32 ? 0 : (a << b) >>> 0;
              case ">>": return b >= 32 ? 0 : a >>> b;
              case "+": return (a + b) >>> 0;
              case "-": return (a - b) >>> 0;
              case "*": return Math.imul(a, b) >>> 0;
              case "/":
                if (b === 0) throw new CalcError(4, node.p);
                return Math.floor(a / b) >>> 0;
              case "%":
                if (b === 0) throw new CalcError(4, node.p);
                return (a % b) >>> 0;
            }
            return 0;
          }
        }
      };

      try {
        cur = lex(S);
        let assignVar = -1;
        let tree: Node;
        if (cur.t === "var") {
          const second = lex(cur.e);
          if (second.t === "=") {
            assignVar = cur.v;
            cur = second;
            advance();
          }
        }
        tree = parseLevel(0);
        if (cur.t !== "end") fail();
        const val = evalNode(tree);
        if (assignVar >= 0) {
          vars[assignVar] = val;
        } else {
          host.output(0);
          host.output(val);
        }
        okCount++;
      } catch (err) {
        if (err instanceof CalcError) {
          host.output(1);
          host.output(err.code);
          host.output(err.pos);
        } else {
          throw err;
        }
      }
    }
    if (end >= n) break;
    start = end + 1;
  }
  host.output(okCount);
}

main();
