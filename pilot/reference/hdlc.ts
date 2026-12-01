const FLAG = 0x7e;
const ESC = 0x7d;

function crc16(data: number[]): number {
  let crc = 0xffff;
  for (const b of data) {
    crc ^= b << 8;
    for (let k = 0; k < 8; k++) {
      if (crc & 0x8000) {
        crc = ((crc << 1) ^ 0x1021) & 0xffff;
      } else {
        crc = (crc << 1) & 0xffff;
      }
    }
  }
  return crc;
}

class Station {
  connected = false;
  expected = 0;
  bytes = 0;
}

class Decoder {
  stations: Station[] = [];
  delivered = 0;

  constructor() {
    for (let i = 0; i < 8; i++) this.stations.push(new Station());
  }

  iFrame(addr: number, ctrl: number, payload: number[]): number[] {
    const st = this.stations[addr];
    if (!st.connected) return [7];
    const ns = (ctrl >> 1) & 7;
    if (ns !== st.expected) return [5, st.expected];
    st.expected = (ns + 1) % 8;
    st.bytes += payload.length;
    this.delivered++;
    const sum = payload.reduce((a, b) => a + b, 0);
    return [0, addr, payload.length, sum];
  }

  sFrame(addr: number): number[] {
    const st = this.stations[addr];
    if (!st.connected) return [7];
    return [0, addr, st.expected];
  }

  uFrame(addr: number, ctrl: number): number[] {
    const st = this.stations[addr];
    const u = ctrl & 0xef;
    if (u === 0x2f) {
      st.connected = true;
      st.expected = 0;
      st.bytes = 0;
      return [0, addr];
    }
    if (u === 0x43) {
      if (!st.connected) return [7];
      st.connected = false;
      return [0, addr, st.bytes];
    }
    return [8];
  }

  frame(content: number[], badEscape: boolean): number[] {
    if (badEscape) return [2];
    if (content.length > 32) return [4];
    if (content.length < 4) return [1];
    const body = content.slice(0, content.length - 2);
    const fcs = (content[content.length - 2] << 8) | content[content.length - 1];
    const crc = crc16(body);
    if (crc !== fcs) return [3, crc];
    const addr = body[0];
    const ctrl = body[1];
    const payload = body.slice(2);
    if (addr >= 8) return [6];
    if ((ctrl & 1) === 0) return this.iFrame(addr, ctrl, payload);
    if (payload.length > 0) return [8];
    if ((ctrl & 3) === 1) return this.sFrame(addr);
    return this.uFrame(addr, ctrl);
  }
}

function main(): void {
  const n = host.input_len();
  const dec = new Decoder();
  let started = false;
  let escaped = false;
  let content: number[] = [];
  for (let i = 0; i < n; i++) {
    const b = host.input(i);
    if (!started) {
      started = b === FLAG;
    } else if (b === FLAG) {
      if (escaped || content.length > 0) {
        for (const v of dec.frame(content, escaped)) host.output(v);
      }
      content = [];
      escaped = false;
    } else if (escaped) {
      content.push(b ^ 0x20);
      escaped = false;
    } else if (b === ESC) {
      escaped = true;
    } else {
      content.push(b);
    }
  }
  host.output(dec.delivered);
  host.output(escaped || content.length > 0 ? 1 : 0);
  dec.stations.forEach((st, addr) => {
    if (st.connected) {
      host.output(addr);
      host.output(st.bytes);
    }
  });
}

main();
