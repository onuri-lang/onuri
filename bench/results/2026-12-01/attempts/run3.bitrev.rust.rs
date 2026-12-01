fn main() {
    let n = host::input_len();
    let mut i = 0;
    while i < n {
        let x = host::input(i);
        let mut ones = 0u32;
        let mut rev = 0u32;
        let mut low = 32u32;
        let mut b = 0u32;
        while b < 32 {
            let bit = (x >> b) & 1;
            if bit == 1 {
                ones += 1;
                if low == 32 {
                    low = b;
                }
            }
            rev |= bit << (31 - b);
            b += 1;
        }
        host::output(ones);
        host::output(rev);
        host::output(low);
        i += 1;
    }
}
