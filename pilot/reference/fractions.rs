fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn main() {
    let (mut num, mut den) = (0u64, 1u64);
    let mut i = 0;
    while i + 1 < host::input_len() {
        let (p, q) = (host::input(i) as u64, host::input(i + 1) as u64);
        num = num * q + p * den;
        den *= q;
        let g = gcd(num, den);
        num /= g;
        den /= g;
        i += 2;
    }
    host::output(num as u32);
    host::output(den as u32);
}
