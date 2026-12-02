declare const host: any;

function trimSp(s: string): string {
  let a = 0;
  let b = s.length;
  while (a < b && s.charCodeAt(a) === 32) a++;
  while (b > a && s.charCodeAt(b - 1) === 32) b--;
  return s.substring(a, b);
}

function isLower(c: number): boolean {
  return c >= 97 && c <= 122;
}
function isDigit(c: number): boolean {
  return c >= 48 && c <= 57;
}

function isName(s: string): boolean {
  if (s.length < 1 || s.length > 8) return false;
  if (!isLower(s.charCodeAt(0))) return false;
  for (let i = 1; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (!isLower(c) && !isDigit(c)) return false;
  }
  return true;
}

interface Line {
  hasLabel: boolean;
  label: string;
  instr: string;
  addr: number;
}

function main(): void {
  const n = host.input_len();
  let src = "";
  for (let i = 0; i < n; i++) src += String.fromCharCode(host.input(i));
  const rawLines = src.split("\n");
  const lines: Line[] = [];
  let addr = 0;
  const labels = new Map<string, number>();
  const labelLine = new Map<string, number>();
  for (let li = 0; li < rawLines.length; li++) {
    let s = rawLines[li];
    const sc = s.indexOf(";");
    if (sc >= 0) s = s.substring(0, sc);
    let hasLabel = false;
    let label = "";
    let instr = s;
    const co = s.indexOf(":");
    if (co >= 0) {
      hasLabel = true;
      label = trimSp(s.substring(0, co));
      instr = s.substring(co + 1);
    }
    instr = trimSp(instr);
    const ln: Line = { hasLabel, label, instr, addr: -1 };
    if (hasLabel && isName(label) && !labels.has(label)) {
      labels.set(label, addr);
      labelLine.set(label, li);
    }
    if (instr.length > 0) {
      ln.addr = addr;
      addr++;
    }
    lines.push(ln);
  }

  const spec: { [k: string]: string[] } = {
    halt: [],
    nop: [],
    ldi: ["r", "i"],
    add: ["r", "r", "r"],
    sub: ["r", "r", "r"],
    and: ["r", "r", "r"],
    or: ["r", "r", "r"],
    mov: ["r", "r"],
    jmp: ["l"],
    jz: ["r", "l"],
  };

  const words: number[] = [];
  const errs: number[] = [];

  for (let li = 0; li < lines.length; li++) {
    const ln = lines[li];
    let err = 0;
    if (ln.hasLabel) {
      if (!isName(ln.label)) err = 1;
      else if (labelLine.get(ln.label) !== li) err = 5;
    }
    if (ln.instr.length === 0) {
      if (err) errs.push(li + 1, err);
      continue;
    }
    const sp = ln.instr.indexOf(" ");
    const mn = sp >= 0 ? ln.instr.substring(0, sp) : ln.instr;
    const rest = sp >= 0 ? ln.instr.substring(sp + 1) : "";
    let ops: string[] = [];
    if (rest.split(" ").join("").length > 0) {
      ops = rest.split(",").map(trimSp);
    }
    const vals: number[] = [];
    if (!err) {
      if (!Object.prototype.hasOwnProperty.call(spec, mn)) err = 1;
      else {
        const kinds = spec[mn];
        if (kinds.length !== ops.length) err = 1;
        else {
          for (let k = 0; k < kinds.length && !err; k++) {
            const o = ops[k];
            const kind = kinds[k];
            if (kind === "r") {
              if (o.length === 2 && o.charCodeAt(0) === 114 && o.charCodeAt(1) >= 48 && o.charCodeAt(1) <= 55) {
                vals.push(o.charCodeAt(1) - 48);
              } else err = 2;
            } else if (kind === "i") {
              if (o.length > 0 && isDigit(o.charCodeAt(0))) {
                let all = true;
                for (let j = 0; j < o.length; j++) if (!isDigit(o.charCodeAt(j))) all = false;
                if (!all) err = 1;
                else {
                  let j = 0;
                  while (j < o.length - 1 && o.charCodeAt(j) === 48) j++;
                  const t = o.substring(j);
                  if (t.length > 3) err = 3;
                  else {
                    const v = parseInt(t, 10);
                    if (v > 255) err = 3;
                    else vals.push(v);
                  }
                }
              } else if (isName(o)) {
                if (!labels.has(o)) err = 4;
                else {
                  const v = labels.get(o)!;
                  if (v > 255) err = 3;
                  else vals.push(v);
                }
              } else err = 1;
            } else {
              if (!isName(o)) err = 1;
              else if (!labels.has(o)) err = 4;
              else {
                const v = labels.get(o)!;
                if (mn === "jz") {
                  const off = v - (ln.addr + 1);
                  if (off < -16 || off > 15) err = 6;
                  else vals.push(off & 31);
                } else vals.push(v);
              }
            }
          }
        }
      }
    }
    if (err) {
      errs.push(li + 1, err);
      continue;
    }
    let w = 0;
    switch (mn) {
      case "halt": w = 0; break;
      case "nop": w = 0x5000; break;
      case "ldi": w = 0x1000 | (vals[0] << 8) | vals[1]; break;
      case "add": w = 0x2000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
      case "sub": w = 0x3000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
      case "and": w = 0x4000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
      case "or": w = 0x5000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
      case "mov": w = 0x5000 | (vals[0] << 8) | (vals[1] << 4) | vals[1]; break;
      case "jmp": w = 0x6000 | vals[0]; break;
      case "jz": w = 0x7000 | (vals[0] << 8) | vals[1]; break;
    }
    words.push(w >>> 0);
  }

  if (errs.length === 0) {
    for (const w of words) host.output(w);
    host.output(words.length);
  } else {
    host.output(65536);
    for (const e of errs) host.output(e);
    host.output(errs.length / 2);
  }
}

main();
