declare const host: any;

function gcd(a: number, b: number): number {
  while (b !== 0) {
    const t = a % b;
    a = b;
    b = t;
  }
  return a;
}

function main(): void {
  const n = host.input_len();
  let num = 0;
  let den = 1;
  for (let i = 0; i + 1 < n; i += 2) {
    const a = host.input(i);
    const b = host.input(i + 1);
    // num/den + a/b, kept in lowest terms; lcm of dens 1..12 is 27720, so this stays small
    const g = gcd(den, b);
    const l = (den / g) * b;
    num = num * (l / den) + a * (l / b);
    den = l;
    const r = gcd(num, den);
    num /= r;
    den /= r;
  }
  host.output(num);
  host.output(den);
}

main();
