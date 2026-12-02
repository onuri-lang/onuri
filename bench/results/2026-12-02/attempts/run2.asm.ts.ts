declare const host: any;

function isName(s: string): boolean {
  if (s.length < 1 || s.length > 8) return false;
  const c0 = s.charCodeAt(0);
  if (c0 < 97 || c0 > 122) return false;
  for (let i = 1; i < s.length; i++) {
    const c = s.charCodeAt(i);
    const ok = (c >= 97 && c <= 122) || (c >= 48 && c <= 57);
    if (!ok) return false;
  }
  return true;
}

function trimSp(s: string): string {
  let a = 0;
  let b = s.length;
  while (a < b && s.charCodeAt(a) === 32) a++;
  while (b > a && s.charCodeAt(b - 1) === 32) b--;
  return s.substring(a, b);
}

function isDigit(c: number): boolean {
  return c >= 48 && c <= 57;
}

interface LineInfo {
  labelPart: string | null;
  instr: string;
  addr: number; // -1 if no instruction
}

function main(): void {
  const n = host.input_len();
  let src = "";
  for (let i = 0; i < n; i++) src += String.fromCharCode(host.input(i));
  const rawLines = src.split("\n");

  const lines: LineInfo[] = [];
  const labels = new Map<string, number>();
  const labelErr: number[] = [];
  let addr = 0;
  for (let li = 0; li < rawLines.length; li++) {
    let s = rawLines[li];
    const sc = s.indexOf(";");
    if (sc >= 0) s = s.substring(0, sc);
    let labelPart: string | null = null;
    let instr: string;
    const col = s.indexOf(":");
    if (col >= 0) {
      labelPart = trimSp(s.substring(0, col));
      instr = trimSp(s.substring(col + 1));
    } else {
      instr = trimSp(s);
    }
    let err = 0;
    if (labelPart !== null) {
      if (!isName(labelPart)) err = 1;
      else if (labels.has(labelPart)) err = 5;
      else labels.set(labelPart, addr);
    }
    labelErr.push(err);
    let a = -1;
    if (instr.length > 0) {
      a = addr;
      addr++;
    }
    lines.push({ labelPart, instr, addr: a });
  }
  const count = addr;

  const words: number[] = [];
  const errors: number[] = [];

  const counts: { [k: string]: number } = {
    halt: 0, nop: 0, ldi: 2, add: 3, sub: 3, and: 3, or: 3, mov: 2, jmp: 1, jz: 2,
  };

  for (let li = 0; li < lines.length; li++) {
    const L = lines[li];
    let err = labelErr[li];
    if (err === 0 && L.addr >= 0) {
      const ins = L.instr;
      const sp = ins.indexOf(" ");
      const mn = sp >= 0 ? ins.substring(0, sp) : ins;
      const rest = sp >= 0 ? ins.substring(sp + 1) : "";
      let ops: string[] = [];
      if (rest.split(" ").join("").length > 0) {
        ops = rest.split(",").map(trimSp);
      }
      let word = 0;
      if (!Object.prototype.hasOwnProperty.call(counts, mn)) {
        err = 1;
      } else if (ops.length !== counts[mn]) {
        err = 1;
      } else {
        const vals: number[] = [];
        const reg = (o: string): number => {
          if (o.length === 2 && o.charCodeAt(0) === 114) {
            const c = o.charCodeAt(1);
            if (c >= 48 && c <= 55) return c - 48;
          }
          err = 2;
          return 0;
        };
        const imm = (o: string): number => {
          if (o.length > 0 && isDigit(o.charCodeAt(0))) {
            for (let i = 0; i < o.length; i++) {
              if (!isDigit(o.charCodeAt(i))) { err = 1; return 0; }
            }
            let k = 0;
            while (k < o.length - 1 && o.charCodeAt(k) === 48) k++;
            const t = o.substring(k);
            if (t.length > 3) { err = 3; return 0; }
            const v = parseInt(t, 10);
            if (v > 255) { err = 3; return 0; }
            return v;
          }
          if (isName(o)) {
            if (!labels.has(o)) { err = 4; return 0; }
            const v = labels.get(o)!;
            if (v > 255) { err = 3; return 0; }
            return v;
          }
          err = 1;
          return 0;
        };
        const lab = (o: string): number => {
          if (!isName(o)) { err = 1; return 0; }
          if (!labels.has(o)) { err = 4; return 0; }
          return labels.get(o)!;
        };
        const kinds: { [k: string]: string } = {
          halt: "", nop: "", ldi: "ri", add: "rrr", sub: "rrr", and: "rrr", or: "rrr",
          mov: "rr", jmp: "l", jz: "rl",
        };
        const kind = kinds[mn];
        for (let i = 0; i < kind.length && err === 0; i++) {
          const k = kind[i];
          let v = 0;
          if (k === "r") v = reg(ops[i]);
          else if (k === "i") v = imm(ops[i]);
          else {
            v = lab(ops[i]);
            if (err === 0 && mn === "jz") {
              const off = v - (L.addr + 1);
              if (off < -16 || off > 15) err = 6;
              else v = off & 31;
            }
          }
          vals.push(v);
        }
        if (err === 0) {
          switch (mn) {
            case "halt": word = 0x0000; break;
            case "nop": word = 0x5000; break;
            case "ldi": word = 0x1000 | (vals[0] << 8) | vals[1]; break;
            case "add": word = 0x2000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
            case "sub": word = 0x3000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
            case "and": word = 0x4000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
            case "or": word = 0x5000 | (vals[0] << 8) | (vals[1] << 4) | vals[2]; break;
            case "mov": word = 0x5000 | (vals[0] << 8) | (vals[1] << 4) | vals[1]; break;
            case "jmp": word = 0x6000 | vals[0]; break;
            case "jz": word = 0x7000 | (vals[0] << 8) | vals[1]; break;
          }
        }
      }
      words.push(word >>> 0);
    }
    if (err !== 0) {
      errors.push(li + 1, err);
    }
  }

  if (errors.length === 0) {
    for (const w of words) host.output(w);
    host.output(count);
  } else {
    host.output(65536);
    for (const e of errors) host.output(e);
    host.output(errors.length / 2);
  }
}

main();
