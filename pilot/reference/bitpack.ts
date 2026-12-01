type Kind = "unsigned" | "signed" | "reserved";

interface Field {
  kind: Kind;
  width: number;
}

function describe(d: number): Field {
  if (d >= 1 && d <= 32) return { kind: "unsigned", width: d };
  if (d >= 65 && d <= 96) return { kind: "signed", width: d - 64 };
  return { kind: "reserved", width: d - 128 };
}

class BitReader {
  data: number[];
  pos = 0;
  constructor(data: number[]) {
    this.data = data;
  }
  read(width: number): bigint {
    let v = 0n;
    for (let i = 0; i < width; i++) {
      const bit = (this.data[this.pos >> 3] >> (7 - (this.pos % 8))) & 1;
      v = (v << 1n) | BigInt(bit);
      this.pos++;
    }
    return v;
  }
}

class BitWriter {
  bytes: number[] = [];
  used = 0;
  write(v: bigint, width: number): void {
    for (let b = 0; b < width; b++) {
      if (this.used % 8 === 0) this.bytes.push(0);
      if ((v >> BigInt(b)) & 1n) {
        this.bytes[this.bytes.length - 1] |= 1 << (this.used % 8);
      }
      this.used++;
    }
  }
}

function mask(w: number): bigint {
  return (1n << BigInt(w)) - 1n;
}

function toSigned(u: bigint, w: number): bigint {
  return (u >> BigInt(w - 1)) & 1n ? u - (1n << BigInt(w)) : u;
}

function zigzag(d: bigint, w: number): bigint {
  const doubled = d << 1n;
  if ((d >> BigInt(w - 1)) & 1n) return (doubled ^ mask(w)) & mask(w);
  return doubled & mask(w);
}

function main(): void {
  const data: number[] = [];
  for (let i = 0; i < host.input_len(); i++) data.push(host.input(i));
  const f = data[0];
  const fields = data.slice(1, 1 + f).map(describe);
  const r = data[1 + f];
  const stream = data.slice(2 + f);
  const width = fields.reduce((s, x) => s + x.width, 0);

  if (stream.length * 8 < r * width) {
    host.output(0xffffffff);
    host.output(Math.floor((stream.length * 8) / width));
    return;
  }

  const reader = new BitReader(stream);
  const records: bigint[][] = [];
  for (let i = 0; i < r; i++) records.push(fields.map((x) => reader.read(x.width)));

  for (let i = 0; i < r; i++) {
    for (let j = 0; j < f; j++) {
      if (fields[j].kind === "reserved" && records[i][j] !== 0n) {
        host.output(0xfffffffe);
        host.output(i);
        host.output(j);
        return;
      }
    }
  }

  if (r > 0) {
    fields.forEach((x, j) => {
      if (x.kind === "reserved") return;
      let column = records.map((rec) => rec[j]);
      if (x.kind === "signed") column = column.map((u) => toSigned(u, x.width));
      let lo = column[0];
      let hi = column[0];
      for (const v of column) {
        if (v < lo) lo = v;
        if (v > hi) hi = v;
      }
      host.output(Number(BigInt.asUintN(32, lo)));
      host.output(Number(BigInt.asUintN(32, hi)));
    });
  }

  const writer = new BitWriter();
  records.forEach((rec, i) => {
    for (let j = f - 1; j >= 0; j--) {
      const x = fields[j];
      if (x.kind === "reserved") continue;
      const prev = i > 0 ? records[i - 1][j] : 0n;
      const d = (rec[j] - prev) & mask(x.width);
      const z = x.kind === "signed" ? zigzag(d, x.width) : d;
      writer.write(z, x.width);
    }
  });
  for (const b of writer.bytes) host.output(b);
  host.output(writer.bytes.length);
}

main();
