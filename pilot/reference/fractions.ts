function gcd(a: number, b: number): number {
  while (b !== 0) [a, b] = [b, a % b];
  return a;
}

function main(): void {
  let num = 0, den = 1;
  for (let i = 0; i + 1 < host.input_len(); i += 2) {
    const p = host.input(i), q = host.input(i + 1);
    [num, den] = [num * q + p * den, den * q];
    const g = gcd(num, den);
    num /= g;
    den /= g;
  }
  host.output(num);
  host.output(den);
}

main();
