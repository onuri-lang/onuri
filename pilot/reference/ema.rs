fn main() {
    let mut s = host::input(0) as f64;
    let mut best = s;
    host::output(s as u32);
    for i in 1..host::input_len() {
        s += (host::input(i) as f64 - s) * 0.25;
        best = best.max(s);
        host::output(s as u32);
    }
    host::output(best as u32);
}
