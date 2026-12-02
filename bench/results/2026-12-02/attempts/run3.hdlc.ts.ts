declare const host: any;

function crc16(bytes: number[], len: number): number {
  let crc = 0xffff;
  for (let i = 0; i < len; i++) {
    crc = crc ^ (bytes[i] << 8);
    for (let k = 0; k < 8; k++) {
      if (crc & 0x8000) crc = ((crc << 1) ^ 0x1021) & 0xffff;
      else crc = (crc << 1) & 0xffff;
    }
  }
  return crc & 0xffff;
}

function main(): void {
  const n = host.input_len();
  const connected: boolean[] = [false, false, false, false, false, false, false, false];
  const expected: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const count: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  let delivered = 0;
  const out = (v: number) => host.output(v >>> 0);

  const processFrame = (raw: number[]) => {
    const content: number[] = [];
    let bad = false;
    for (let i = 0; i < raw.length; i++) {
      if (raw[i] === 0x7d) {
        if (i + 1 >= raw.length) {
          bad = true;
          break;
        }
        content.push(raw[i + 1] ^ 0x20);
        i++;
      } else {
        content.push(raw[i]);
      }
    }
    if (bad) { out(2); return; }
    if (content.length > 32) { out(4); return; }
    if (content.length < 4) { out(1); return; }
    const L = content.length;
    const fcs = (content[L - 2] << 8) | content[L - 1];
    const crc = crc16(content, L - 2);
    if (fcs !== crc) { out(3); out(crc); return; }
    const addr = content[0];
    if (addr >= 8) { out(6); return; }
    const c = content[1];
    const plen = L - 4;
    if ((c & 1) === 0) {
      const ns = (c >> 1) & 7;
      if (!connected[addr]) { out(7); return; }
      if (ns !== expected[addr]) { out(5); out(expected[addr]); return; }
      let sum = 0;
      for (let i = 2; i < L - 2; i++) sum += content[i];
      out(0); out(addr); out(plen); out(sum);
      expected[addr] = (ns + 1) % 8;
      count[addr] += plen;
      delivered++;
      return;
    }
    if (plen !== 0) { out(8); return; }
    if ((c & 3) === 1) {
      if (!connected[addr]) { out(7); return; }
      out(0); out(addr); out(expected[addr]);
      return;
    }
    const u = c & 0xef;
    if (u === 0x2f) {
      connected[addr] = true;
      expected[addr] = 0;
      count[addr] = 0;
      out(0); out(addr);
    } else if (u === 0x43) {
      if (!connected[addr]) { out(7); return; }
      out(0); out(addr); out(count[addr]);
      connected[addr] = false;
    } else {
      out(8);
    }
  };

  let seenFlag = false;
  let raw: number[] = [];
  for (let i = 0; i < n; i++) {
    const b = host.input(i);
    if (b === 0x7e) {
      if (seenFlag && raw.length > 0) processFrame(raw);
      raw = [];
      seenFlag = true;
    } else if (seenFlag) {
      raw.push(b);
    }
  }
  const incomplete = seenFlag && raw.length > 0;
  out(delivered);
  out(incomplete ? 1 : 0);
  for (let a = 0; a < 8; a++) {
    if (connected[a]) { out(a); out(count[a]); }
  }
}

main();
