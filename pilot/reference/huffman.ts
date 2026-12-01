class Stop {
  status: number;
  constructor(status: number) {
    this.status = status;
  }
}

/** Canonical codes (DEFLATE order) for the lengths; 0 means no code. */
function canonical(lens: number[]): number[] {
  const longest = Math.max(0, ...lens);
  const bl = new Array(longest + 1).fill(0);
  for (const l of lens) if (l > 0) bl[l]++;
  const next = new Array(longest + 1).fill(0);
  let code = 0;
  for (let l = 1; l <= longest; l++) {
    code = (code + bl[l - 1]) * 2;
    next[l] = code;
  }
  return lens.map((l) => (l > 0 ? next[l]++ : 0));
}

class BitReader {
  data: number[];
  pos = 0;
  constructor(data: number[]) {
    this.data = data;
  }
  total(): number {
    return this.data.length * 8;
  }
  read(): number {
    if (this.pos >= this.total()) throw new Stop(3);
    const bit = (this.data[this.pos >> 3] >> (7 - (this.pos % 8))) & 1;
    this.pos++;
    return bit;
  }
}

class BitWriter {
  bytes: number[] = [];
  used = 0;
  write(code: number, length: number): void {
    for (let j = length - 1; j >= 0; j--) {
      if (this.used % 8 === 0) this.bytes.push(0);
      if (Math.floor(code / 2 ** j) % 2 === 1) {
        this.bytes[this.bytes.length - 1] |= 1 << (7 - (this.used % 8));
      }
      this.used++;
    }
  }
}

function decodeOne(reader: BitReader, lens: number[], codes: number[]): number {
  let code = 0;
  let k = 0;
  for (;;) {
    code = code * 2 + reader.read();
    k++;
    for (let s = 0; s < lens.length; s++) {
      if (lens[s] === k && codes[s] === code) return s;
    }
    const prefix = lens.some((l, s) => l > k && Math.floor(codes[s] / 2 ** (l - k)) === code);
    if (!prefix) throw new Stop(2);
  }
}

function huffmanLengths(freq: number[]): number[] {
  const n = freq.length;
  const lens = new Array(n).fill(0);
  let nodes: [number, number][] = [];
  for (let s = 0; s < n; s++) if (freq[s] > 0) nodes.push([freq[s], s]);
  if (nodes.length === 0) return lens;
  if (nodes.length === 1) {
    lens[nodes[0][1]] = 1;
    return lens;
  }
  const parent = new Map<number, number>();
  let nextId = 16;
  while (nodes.length > 1) {
    nodes.sort((x, y) => x[0] - y[0] || x[1] - y[1]);
    const [a, b] = nodes;
    nodes = nodes.slice(2);
    parent.set(a[1], nextId);
    parent.set(b[1], nextId);
    nodes.push([a[0] + b[0], nextId]);
    nextId++;
  }
  for (let s = 0; s < n; s++) {
    if (freq[s] === 0) continue;
    let depth = 0;
    let v = s;
    while (parent.has(v)) {
      v = parent.get(v)!;
      depth++;
    }
    lens[s] = depth;
  }
  return lens;
}

function main(): void {
  const data: number[] = [];
  for (let i = 0; i < host.input_len(); i++) data.push(host.input(i));
  const n = data[0];
  const lens = data.slice(1, 1 + n);
  const count = data[1 + n];
  const stream = data.slice(2 + n);

  let kraft = 0;
  for (const l of lens) if (l > 0) kraft += 1 << (7 - l);
  if (kraft > 128) {
    host.output(1);
    return;
  }
  if (kraft === 0 && count > 0) {
    host.output(4);
    return;
  }

  const codes = canonical(lens);
  const reader = new BitReader(stream);
  const decoded: number[] = [];
  try {
    for (let i = 0; i < count; i++) {
      const s = decodeOne(reader, lens, codes);
      host.output(s);
      decoded.push(s);
    }
  } catch (e) {
    if (e instanceof Stop) {
      host.output(e.status);
      return;
    }
    throw e;
  }
  host.output(0);
  host.output(reader.total() - reader.pos);

  const freq = new Array(n).fill(0);
  for (const s of decoded) freq[s]++;
  const fresh = huffmanLengths(freq);
  for (const l of fresh) host.output(l);
  let total = 0;
  for (let s = 0; s < n; s++) total += freq[s] * fresh[s];
  host.output(total);

  const freshCodes = canonical(fresh);
  const writer = new BitWriter();
  for (const s of decoded) writer.write(freshCodes[s], fresh[s]);
  for (const b of writer.bytes) host.output(b);
  host.output(writer.bytes.length);
}

main();
