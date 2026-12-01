const ALU: Record<string, number> = { add: 2, sub: 3, and: 4, or: 5 };
const OPERANDS: Record<string, number> = {
  halt: 0,
  nop: 0,
  jmp: 1,
  ldi: 2,
  mov: 2,
  jz: 2,
  add: 3,
  sub: 3,
  and: 3,
  or: 3,
};

class AsmError {
  code: number;
  constructor(code: number) {
    this.code = code;
  }
}

function trimSpaces(s: string): string {
  let a = 0;
  let e = s.length;
  while (a < e && s[a] === " ") a++;
  while (e > a && s[e - 1] === " ") e--;
  return s.slice(a, e);
}

function isName(s: string): boolean {
  return /^[a-z][a-z0-9]{0,7}$/.test(s);
}

function splitLine(line: string): [string | null, string] {
  const semi = line.indexOf(";");
  if (semi >= 0) line = line.slice(0, semi);
  const colon = line.indexOf(":");
  if (colon < 0) return [null, trimSpaces(line)];
  return [trimSpaces(line.slice(0, colon)), trimSpaces(line.slice(colon + 1))];
}

function register(s: string): number {
  if (/^r[0-7]$/.test(s)) return s.charCodeAt(1) - 48;
  throw new AsmError(2);
}

function labelValue(s: string, labels: Map<string, number>): number {
  if (!isName(s)) throw new AsmError(1);
  const v = labels.get(s);
  if (v === undefined) throw new AsmError(4);
  return v;
}

function immediate(s: string, labels: Map<string, number>): number {
  let v: number;
  if (/^[0-9]/.test(s)) {
    if (!/^[0-9]+$/.test(s)) throw new AsmError(1);
    v = Number(s);
  } else {
    v = labelValue(s, labels);
  }
  if (v > 255) throw new AsmError(3);
  return v;
}

function encode(instr: string, addr: number, labels: Map<string, number>): number {
  const sp = instr.indexOf(" ");
  const mnemonic = sp < 0 ? instr : instr.slice(0, sp);
  const rest = sp < 0 ? "" : trimSpaces(instr.slice(sp + 1));
  const ops = rest === "" ? [] : rest.split(",").map(trimSpaces);
  if (!Object.hasOwn(OPERANDS, mnemonic) || ops.length !== OPERANDS[mnemonic]) {
    throw new AsmError(1);
  }
  switch (mnemonic) {
    case "halt":
      return 0;
    case "nop":
      return 0x5000;
    case "ldi": {
      const d = register(ops[0]);
      return 0x1000 | (d << 8) | immediate(ops[1], labels);
    }
    case "mov": {
      const d = register(ops[0]);
      const a = register(ops[1]);
      return 0x5000 | (d << 8) | (a << 4) | a;
    }
    case "jmp":
      return 0x6000 | labelValue(ops[0], labels);
    case "jz": {
      const a = register(ops[0]);
      const offset = labelValue(ops[1], labels) - (addr + 1);
      if (offset < -16 || offset > 15) throw new AsmError(6);
      return 0x7000 | (a << 8) | (offset & 31);
    }
  }
  const d = register(ops[0]);
  const a = register(ops[1]);
  const b = register(ops[2]);
  return (ALU[mnemonic] << 12) | (d << 8) | (a << 4) | b;
}

function main(): void {
  let text = "";
  for (let i = 0; i < host.input_len(); i++) text += String.fromCharCode(host.input(i));
  const lines = text.split("\n");
  const labels = new Map<string, number>();
  const labelErrors: number[] = new Array(lines.length).fill(0);
  let addr = 0;
  lines.forEach((line, i) => {
    const [label, instr] = splitLine(line);
    if (label !== null) {
      if (!isName(label)) labelErrors[i] = 1;
      else if (labels.has(label)) labelErrors[i] = 5;
      else labels.set(label, addr);
    }
    if (instr !== "") addr++;
  });
  const words: number[] = [];
  const errors: [number, number][] = [];
  addr = 0;
  lines.forEach((line, i) => {
    const instr = splitLine(line)[1];
    let err = labelErrors[i];
    if (instr !== "") {
      try {
        words.push(encode(instr, addr, labels));
      } catch (e) {
        if (!(e instanceof AsmError)) throw e;
        if (err === 0) err = e.code;
      }
      addr++;
    }
    if (err !== 0) errors.push([i + 1, err]);
  });
  if (errors.length > 0) {
    host.output(65536);
    for (const [line, code] of errors) {
      host.output(line);
      host.output(code);
    }
    host.output(errors.length);
  } else {
    for (const w of words) host.output(w);
    host.output(words.length);
  }
}

main();
