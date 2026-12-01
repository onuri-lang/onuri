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
    num = num * b + a * den;
    den = den * b;
    const g = gcd(num, den);
    num /= g;
    den /= g;
  }
  host.output(num);
  host.output(den);
}

main();
