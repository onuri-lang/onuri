declare const host: any;

function crc16(bytes: number[], n: number): number {
  let crc = 0xffff;
  for (let i = 0; i < n; i++) {
    crc = (crc ^ (bytes[i] << 8)) & 0xffff;
    for (let k = 0; k < 8; k++) {
      if (crc & 0x8000) crc = ((crc << 1) ^ 0x1021) & 0xffff;
      else crc = (crc << 1) & 0xffff;
    }
  }
  return crc;
}

function main() {
  const len = host.input_len() >>> 0;
  const inp: number[] = [];
  for (let i = 0; i < len; i++) inp.push(host.input(i) >>> 0);

  const connected: boolean[] = [false, false, false, false, false, false, false, false];
  const expected: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  const count: number[] = [0, 0, 0, 0, 0, 0, 0, 0];
  let delivered = 0;
  const out = (v: number) => host.output(v >>> 0);

  const processFrame = (content: number[], badEscape: boolean) => {
    if (badEscape) { out(2); return; }
    const n = content.length;
    if (n > 32) { out(4); return; }
    if (n < 4) { out(1); return; }
    const fcs = (content[n - 2] << 8) | content[n - 1];
    const crc = crc16(content, n - 2);
    if (fcs !== crc) { out(3); out(crc); return; }
    const addr = content[0];
    if (addr >= 8) { out(6); return; }
    const c = content[1];
    const plen = n - 4;
    if ((c & 1) === 0) {
      const ns = (c >> 1) & 7;
      if (!connected[addr]) { out(7); return; }
      if (ns !== expected[addr]) { out(5); out(expected[addr]); return; }
      let sum = 0;
      for (let i = 2; i < n - 2; i++) sum += content[i];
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

  let i = 0;
  while (i < len && inp[i] !== 0x7e) i++;
  let incomplete = false;
  if (i < len) {
    i++;
    let content: number[] = [];
    let rawCount = 0;
    let esc = false;
    let bad = false;
    for (; i < len; i++) {
      const b = inp[i];
      if (b === 0x7e) {
        if (esc) bad = true;
        if (rawCount > 0) processFrame(content, bad);
        content = [];
        rawCount = 0;
        esc = false;
        bad = false;
        continue;
      }
      rawCount++;
      if (esc) {
        content.push((b ^ 0x20) & 0xff);
        esc = false;
      } else if (b === 0x7d) {
        esc = true;
      } else {
        content.push(b);
      }
    }
    if (rawCount > 0) incomplete = true;
  }

  out(delivered);
  out(incomplete ? 1 : 0);
  for (let a = 0; a < 8; a++) {
    if (connected[a]) { out(a); out(count[a]); }
  }
}

main();
