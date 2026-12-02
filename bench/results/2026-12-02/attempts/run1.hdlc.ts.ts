declare const host: any;

function crc16(bytes: number[], len: number): number {
  let crc = 0xffff;
  for (let i = 0; i < len; i++) {
    crc = (crc ^ (bytes[i] << 8)) & 0xffff;
    for (let k = 0; k < 8; k++) {
      if (crc & 0x8000) crc = ((crc << 1) ^ 0x1021) & 0xffff;
      else crc = (crc << 1) & 0xffff;
    }
  }
  return crc;
}

function main(): void {
  const n: number = host.input_len();
  const connected: boolean[] = new Array(8).fill(false);
  const expected: number[] = new Array(8).fill(0);
  const count: number[] = new Array(8).fill(0);
  let delivered = 0;

  const out = (v: number) => host.output(v >>> 0);

  const processFrame = (content: number[], badEscape: boolean) => {
    if (badEscape) { out(2); return; }
    const len = content.length;
    if (len > 32) { out(4); return; }
    if (len < 4) { out(1); return; }
    const dataLen = len - 2;
    const fcs = (content[len - 2] << 8) | content[len - 1];
    const crc = crc16(content, dataLen);
    if (crc !== fcs) { out(3); out(crc); return; }
    const addr = content[0];
    if (addr >= 8) { out(6); return; }
    const c = content[1];
    const payloadLen = dataLen - 2;
    if ((c & 1) === 0) {
      const ns = (c >> 1) & 7;
      if (!connected[addr]) { out(7); return; }
      if (ns !== expected[addr]) { out(5); out(expected[addr]); return; }
      let sum = 0;
      for (let i = 2; i < dataLen; i++) sum += content[i];
      out(0); out(addr); out(payloadLen); out(sum);
      expected[addr] = (ns + 1) % 8;
      count[addr] += payloadLen;
      delivered++;
      return;
    }
    if (payloadLen !== 0) { out(8); return; }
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

  let started = false;
  let content: number[] = [];
  let rawCount = 0;
  let escPending = false;
  let badEscape = false;

  for (let i = 0; i < n; i++) {
    const b: number = host.input(i);
    if (b === 0x7e) {
      if (started) {
        if (escPending) { badEscape = true; }
        if (rawCount > 0) processFrame(content, badEscape);
      }
      started = true;
      content = [];
      rawCount = 0;
      escPending = false;
      badEscape = false;
      continue;
    }
    if (!started) continue;
    rawCount++;
    if (escPending) {
      content.push((b ^ 0x20) & 0xff);
      escPending = false;
    } else if (b === 0x7d) {
      escPending = true;
    } else {
      content.push(b);
    }
  }

  const incomplete = started && rawCount > 0 ? 1 : 0;
  out(delivered);
  out(incomplete);
  for (let a = 0; a < 8; a++) {
    if (connected[a]) { out(a); out(count[a]); }
  }
}

main();
