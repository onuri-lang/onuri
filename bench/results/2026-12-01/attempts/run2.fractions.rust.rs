fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn main() {
    let len = host::input_len();
    let mut n: u64 = 0;
    let mut d: u64 = 1;
    let mut i = 0;
    while i + 1 < len {
        let a = host::input(i) as u64;
        let b = host::input(i + 1) as u64;
        n = n * b + a * d;
        d *= b;
        let g = gcd(n, d);
        if g > 1 {
            n /= g;
            d /= g;
        }
        i += 2;
    }
    if n == 0 {
        d = 1;
    }
    host::output(n as u32);
    host::output(d as u32);
}
