fn main() {
    for i in 0..host::input_len() {
        let x = host::input(i);
        let (mut ones, mut rev, mut low) = (0, 0u32, 32);
        for b in 0..32 {
            if (x >> b) & 1 == 1 {
                ones += 1;
                rev |= 1 << (31 - b);
                if low == 32 {
                    low = b;
                }
            }
        }
        host::output(ones);
        host::output(rev);
        host::output(low);
    }
}
