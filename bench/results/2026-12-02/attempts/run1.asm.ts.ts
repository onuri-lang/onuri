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
  label: string | null;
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
  for (const raw of rawLines) {
    let s = raw;
    const sc = s.indexOf(";");
    if (sc >= 0) s = s.substring(0, sc);
    let label: string | null = null;
    let instr: string;
    const co = s.indexOf(":");
    if (co >= 0) {
      label = trimSp(s.substring(0, co));
      instr = trimSp(s.substring(co + 1));
    } else {
      instr = trimSp(s);
    }
    lines.push({ label, instr, addr });
    if (instr.length > 0) addr++;
  }
  const total = addr;

  // Pass 1: labels
  const labels = new Map<string, number>();
  const labelErr: number[] = [];
  for (let i = 0; i < lines.length; i++) {
    const L = lines[i];
    labelErr.push(0);
    if (L.label !== null) {
      if (!isName(L.label)) {
        labelErr[i] = 1;
      } else if (labels.has(L.label)) {
        labelErr[i] = 5;
      } else {
        labels.set(L.label, L.addr);
      }
    }
  }

  const arity: Record<string, number> = {
    halt: 0, nop: 0, ldi: 2, add: 3, sub: 3, and: 3, or: 3, mov: 2, jmp: 1, jz: 2,
  };

  const words: number[] = [];
  const errs: number[] = [];

  for (let i = 0; i < lines.length; i++) {
    const L = lines[i];
    let err = labelErr[i];
    let word = 0;
    if (err === 0 && L.instr.length > 0) {
      const sp = L.instr.indexOf(" ");
      const mn = sp >= 0 ? L.instr.substring(0, sp) : L.instr;
      const rest = sp >= 0 ? L.instr.substring(sp + 1) : "";
      if (!Object.prototype.hasOwnProperty.call(arity, mn)) {
        err = 1;
      } else {
        let ops: string[] = [];
        if (rest.split(" ").join("").length > 0) {
          ops = rest.split(",").map(trimSp);
        }
        if (ops.length !== arity[mn]) {
          err = 1;
        } else {
          const vals: number[] = [];
          const reg = (s: string): number => {
            if (s.length === 2 && s.charCodeAt(0) === 114) {
              const c = s.charCodeAt(1);
              if (c >= 48 && c <= 55) return c - 48;
            }
            err = 2;
            return -1;
          };
          const imm = (s: string): number => {
            if (s.length > 0 && isDigit(s.charCodeAt(0))) {
              for (let k = 0; k < s.length; k++) {
                if (!isDigit(s.charCodeAt(k))) { err = 1; return -1; }
              }
              let k = 0;
              while (k < s.length - 1 && s.charCodeAt(k) === 48) k++;
              const t = s.substring(k);
              if (t.length > 3 || parseInt(t, 10) > 255) { err = 3; return -1; }
              return parseInt(t, 10);
            }
            if (isName(s)) {
              const v = labels.get(s);
              if (v === undefined) { err = 4; return -1; }
              if (v > 255) { err = 3; return -1; }
              return v;
            }
            err = 1;
            return -1;
          };
          const lab = (s: string): number => {
            if (!isName(s)) { err = 1; return -1; }
            const v = labels.get(s);
            if (v === undefined) { err = 4; return -1; }
            return v;
          };
          const kinds: Record<string, string> = {
            halt: "", nop: "", ldi: "ri", add: "rrr", sub: "rrr", and: "rrr", or: "rrr",
            mov: "rr", jmp: "l", jz: "rl",
          };
          const kk = kinds[mn];
          for (let k = 0; k < kk.length; k++) {
            const ch = kk[k];
            let v: number;
            if (ch === "r") v = reg(ops[k]);
            else if (ch === "i") v = imm(ops[k]);
            else {
              v = lab(ops[k]);
              if (err === 0 && mn === "jz") {
                const off = v - (L.addr + 1);
                if (off < -16 || off > 15) err = 6;
                else v = off & 31;
              }
            }
            if (err !== 0) break;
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
      }
    }
    if (err !== 0) {
      errs.push(i + 1, err);
    } else if (L.instr.length > 0) {
      words.push(word >>> 0);
    }
  }

  if (errs.length === 0) {
    for (const w of words) host.output(w);
    host.output(total);
  } else {
    host.output(65536);
    for (const e of errs) host.output(e);
    host.output(errs.length / 2);
  }
}

main();
