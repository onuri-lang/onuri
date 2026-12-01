fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn main() {
    let n = host::input_len();
    let mut num: u64 = 0;
    let mut den: u64 = 1;
    let mut i: u32 = 0;
    while i + 1 < n {
        let a = host::input(i) as u64;
        let b = host::input(i + 1) as u64;
        if b != 0 {
            num = num * b + a * den;
            den *= b;
            let g = gcd(num, den);
            if g > 1 {
                num /= g;
                den /= g;
            }
        }
        i += 2;
    }
    if num == 0 {
        den = 1;
    }
    host::output(num as u32);
    host::output(den as u32);
}
