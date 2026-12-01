fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

#[allow(unused_unsafe)]
fn main() {
    let n = unsafe { host::input_len() };
    let mut num: u64 = 0;
    let mut den: u64 = 1;
    let mut i = 0;
    while i + 1 < n {
        let a = unsafe { host::input(i) } as u64;
        let b = unsafe { host::input(i + 1) } as u64;
        if b != 0 {
            num = num * b + a * den;
            den *= b;
            let g = gcd(num, den);
            num /= g;
            den /= g;
        }
        i += 2;
    }
    unsafe {
        host::output(num as u32);
        host::output(den as u32);
    }
}
