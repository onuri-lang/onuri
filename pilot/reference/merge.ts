function merge(a: Uint32Array, b: Uint32Array, out: Uint32Array): void {
  let i = 0;
  let j = 0;
  for (let k = 0; k < out.length; k++) {
    if (j === b.length || (i < a.length && a[i] <= b[j])) {
      out[k] = a[i++];
    } else {
      out[k] = b[j++];
    }
  }
}

function main(): void {
  const na = host.input(0);
  const a = new Uint32Array(na);
  for (let i = 0; i < na; i++) a[i] = host.input(1 + i);
  const nb = host.input(1 + na);
  const b = new Uint32Array(nb);
  for (let i = 0; i < nb; i++) b[i] = host.input(2 + na + i);
  const out = new Uint32Array(na + nb);
  merge(a, b, out);
  for (const v of out) host.output(v);
}

main();
